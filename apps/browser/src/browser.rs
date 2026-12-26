//! What is open, and what happens with it.

use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo::{Command, Prop};
use byo_kit::keys::{KeyStyle, is_shortcut};
use byo_kit::mac_keys;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};

use crate::asks::Ask;
use crate::places::{Mark, Places, Visited};
use crate::tab::{Filling, HISTORY, Tab};
use crate::wire::Value;
use crate::{address, draw, frames, keys, record, theme};

pub const APP: &str = "org.byo.Browser";
const SIZE: (f64, f64) = (1100.0, 720.0);

/// How much may be copied from and to pages
const MOST_COPIED: u64 = 64 << 20;
/// What goes through the pipes, instead of a file
const INLINE: usize = 48 * 1024;

/// What can be read from the clipboard of others for a page, by the names that both use
const COPIED: [&str; 3] = ["text/plain", "text/html", "image/png"];

/// The part without windows. Tests have none.
pub trait Engine {
    fn send(&self, name: &str, values: Value);
    fn ask(&self, name: &str, values: Value) -> Option<Value>;
}

impl Engine for crate::hub::Hub {
    fn send(&self, name: &str, values: Value) {
        Self::send(self, name, values);
    }

    fn ask(&self, name: &str, values: Value) -> Option<Value> {
        Self::ask(self, name, values)
            .map_err(|error| tracing::warn!("{name}: {error}"))
            .ok()
    }
}

/// How the desktop looks
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    pub is_dark: bool,
    pub accent: u32,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            is_dark: true,
            accent: 0x3b_82f6,
        }
    }
}

/// How to start the engine, which may be needed again if it crashes
pub type Start = Box<dyn FnMut(&Look) -> Result<Box<dyn Engine>, String>>;

/// Something that could be meant by what is typed
#[derive(Debug, Clone, PartialEq)]
pub struct Guess {
    pub icon: &'static str,
    pub label: String,
    pub note: String,
    pub url: String,
}

#[derive(Default)]
pub struct Window {
    pub tabs: Vec<u64>,
    pub active: u64,
    pub is_private: bool,
    pub is_full: bool,
    /// Someone has asked for that, not the page.
    pub is_small: bool,
    pub size: (f64, f64),
    /// Where pages are, and how many pixels of the screen are one of ours
    pub space: (f64, f64),
    pub ratio: f64,
    /// What someone types into the address field, until they are done
    pub typed: Option<String>,
    pub is_addressing: bool,
    /// What was in the field when they began
    pub address: String,
    pub guesses: Vec<Guess>,
    pub guess: usize,
    /// Where the field is in the window, and how wide
    pub field: Option<(f64, f64)>,
    pub finding: Option<String>,
    /// What to look for in the history
    pub sought: String,
    pub range: (usize, usize),
    pub parts: draw::Shown,
    /// Pages that were asked whether they can be closed
    pub is_closing: bool,
}

/// What an answer is for
enum Asked {
    /// The left edge of the window, and the field
    Place(u64, &'static str),
    Copied {
        request: u64,
    },
    /// What a page wants to know about all that is copied: what there is still to ask for, and what was found
    CopiedItem {
        request: u64,
        owner: String,
        left: Vec<&'static str>,
        kind: &'static str,
        found: Vec<Value>,
    },
    Unlock(u64, String),
    Entries(u64, String),
    Secret(u64, String),
    Opened(Option<u64>),
}

pub struct Download {
    pub url: String,
    pub path: PathBuf,
    pub since: Instant,
    pub is_shown: bool,
    pub status: String,
}

struct Copy {
    id: String,
    seat: String,
    /// The type and the data
    items: Vec<(String, Vec<u8>)>,
    is_primary: bool,
}

/// What others have copied
struct Others {
    id: String,
    types: Vec<String>,
    is_primary: bool,
}

/// Which passwords there are for a page
struct Entry {
    id: String,
    name: String,
    title: String,
}

pub struct Browser {
    pub out: SharedOut,
    /// What we are called, for IDs in props
    client: String,
    start: Start,
    engine: Option<Box<dyn Engine>>,
    /// Why there is none
    pub trouble: Option<String>,
    /// It was never there, and is being downloaded.
    pub is_missing: bool,
    pub is_fetching: bool,
    /// How to download it
    pub fetch: fn(),
    crashes: Vec<Instant>,
    pub places: Places,
    pub windows: Vec<(u64, Window)>,
    pub tabs: HashMap<u64, Tab>,
    next: u64,
    pub look: Look,
    pub keys: KeyStyle,
    pub search: String,
    pub suggests: bool,
    pub blocks_popups: bool,
    pub has_scripts: bool,
    /// Keys that a page has now, which are ours if it doesn't want them
    pressed: HashMap<u64, (u64, Vec<Prop>)>,
    /// What each key was when it was pressed
    replaced: HashMap<String, Vec<Prop>>,
    asked: HashMap<u64, Asked>,
    downloads: HashMap<u64, Download>,
    copies: Vec<Copy>,
    others: Vec<Others>,
    entries: Vec<Entry>,
    notes: HashMap<u64, u64>,
    opener: Option<String>,
    /// Tabs that were closed, for a while
    closed: Vec<Mark>,
    /// Suggestions that were asked for, and for which window
    guessing: Option<(u64, u64)>,
    /// Dialogs of the engine for a path
    saving: HashMap<u64, u64>,
    /// Pages that wait for files
    picking: Option<u64>,
    is_quitting: bool,
    is_changed: bool,
    player: Option<byo_kit::out::Image>,
    pub now: fn() -> i64,
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// `do-new-tab-3` is `new-tab` for the window 3.
pub fn split(id: &str) -> Option<(&str, u64)> {
    let (name, number) = id.rsplit_once('-')?;
    Some((name, number.parse().ok()?))
}

fn lines<'a>(props: &'a [Prop], name: &str) -> Vec<&'a str> {
    get(props, name).unwrap_or_default().split('\n').collect()
}

impl Browser {
    pub fn new(out: SharedOut, client: String, places: Places, start: Start) -> Self {
        let settings = [
            ("search", "search", "DuckDuckGo"),
            ("suggest", "suggestions", "false"),
            ("popups", "block-pop-ups", "true"),
            ("scripts", "scripts", "true"),
        ];
        out.batch(|em| {
            em.observe_many(&["appearance", "key-bindings", "clipboard", "opener"])?;
            em.upsert("app", "main", &[val("app-id", APP)])?;
            for (id, key, default) in settings {
                em.upsert(
                    "setting",
                    id,
                    &[
                        val("domain", "browser"),
                        val("key", key),
                        val("default", default),
                    ],
                )?;
            }
            Ok(())
        });
        Self {
            out,
            client,
            start,
            engine: None,
            trouble: None,
            is_missing: false,
            is_fetching: false,
            fetch: || (),
            crashes: Vec::new(),
            places,
            windows: Vec::new(),
            tabs: HashMap::new(),
            next: 0,
            look: Look::default(),
            keys: KeyStyle::default(),
            search: "DuckDuckGo".into(),
            suggests: false,
            blocks_popups: true,
            has_scripts: true,
            pressed: HashMap::new(),
            replaced: HashMap::new(),
            asked: HashMap::new(),
            downloads: HashMap::new(),
            copies: Vec::new(),
            others: Vec::new(),
            entries: Vec::new(),
            notes: HashMap::new(),
            opener: None,
            closed: Vec::new(),
            guessing: None,
            saving: HashMap::new(),
            picking: None,
            is_quitting: false,
            is_changed: false,
            player: None,
            now,
        }
    }

    pub fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&self.out);
    }

    fn id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// Whether there is still something to do. Downloads go on without windows.
    pub fn is_needed(&self) -> bool {
        !self.windows.is_empty()
            || self.picking.is_some()
            || self.downloads.values().any(|d| d.status == "InProgress")
    }

    pub fn window(&mut self, n: u64) -> Option<&mut Window> {
        self.windows
            .iter_mut()
            .find(|(id, _)| *id == n)
            .map(|(_, w)| w)
    }

    pub fn at(&self, n: u64) -> Option<&Window> {
        self.windows.iter().find(|(id, _)| *id == n).map(|(_, w)| w)
    }

    /// The tab in front of a window
    pub fn front(&self, n: u64) -> Option<u64> {
        self.at(n)
            .map(|w| w.active)
            .filter(|t| self.tabs.contains_key(t))
    }

    fn tab_of(&self, view: u64) -> Option<u64> {
        self.tabs
            .iter()
            .find(|(_, tab)| tab.view == Some(view))
            .map(|(t, _)| *t)
    }

    fn tell(&self, name: &str, values: Value) {
        if let Some(engine) = &self.engine {
            engine.send(name, values);
        }
    }

    /// Something for the page of a tab
    fn view(&self, t: u64, name: &str, values: Value) {
        let Some(view) = self.tabs.get(&t).and_then(|tab| tab.view) else {
            return;
        };
        if let Value::Record(mut fields) = values {
            fields.push(("view_id".into(), view.into()));
            self.tell(name, Value::Record(fields));
        }
    }

    // The engine

    pub fn start(&mut self) {
        match (self.start)(&self.look) {
            Ok(engine) => {
                if let Some(state) = engine.ask("initialize", record! {}) {
                    for download in state.get("state").get("downloads").list() {
                        engine.send(
                            "remove_inactive_download",
                            record! { id: download.get("id").id() },
                        );
                    }
                }
                engine.send("ui_did_start", record! {});
                engine.send("set_blocks_pop_ups", record! { blocks: self.blocks_popups });
                engine.send(
                    "set_scripting_enabled",
                    record! { enabled: self.has_scripts },
                );
                self.engine = Some(engine);
                (self.trouble, self.is_missing) = (None, false);
            }
            Err(error) => {
                self.is_missing = error.is_empty();
                if !self.is_missing {
                    tracing::error!("{error}");
                }
                self.trouble = Some(error);
            }
        }
    }

    /// The hub has ended, which shouldn't happen. Everything is loaded again, unless that is why.
    pub fn lost(&mut self) {
        self.engine = None;
        self.pressed.clear();
        let now = Instant::now();
        self.crashes
            .retain(|c| now.duration_since(*c) < Duration::from_secs(60));
        self.crashes.push(now);
        for tab in self.tabs.values_mut() {
            tab.view = None;
            tab.asks.clear();
            tab.is_loading = false;
        }
        if self.crashes.len() > 2 {
            self.trouble =
                Some("The part of the browser that shows pages has crashed several times.".into());
        } else {
            self.start();
        }
        for id in std::mem::take(&mut self.downloads).into_keys() {
            self.page(|page| page.remove("task", &format!("load-{id}")));
        }
        let fronts: Vec<u64> = self.windows.iter().map(|(_, w)| w.active).collect();
        for (t, url) in self
            .tabs
            .iter()
            .map(|(t, tab)| (*t, tab.url.clone()))
            .collect::<Vec<_>>()
        {
            // Others are loaded once someone looks at them.
            if fronts.contains(&t) && !address::is_blank(&url) && url != HISTORY {
                self.go(t, &url);
            }
        }
        self.draw_all();
    }

    // Windows and tabs

    pub fn open_window(&mut self, is_private: bool) -> u64 {
        let n = self.id();
        let size = self.windows.last().map_or(SIZE, |(_, w)| w.size);
        self.page(|page| draw::window(n, size, is_private, page));
        let window = Window {
            is_private,
            size,
            ratio: 1.0,
            ..Window::default()
        };
        self.windows.push((n, window));
        n
    }

    pub fn open_tab(&mut self, n: u64, is_front: bool) -> u64 {
        let t = self.id();
        self.tabs.insert(t, Tab::new(n));
        self.page(|page| {
            page.patch_with("view", &format!("pages-{n}"), |page| draw::page(t, page))
        });
        if let Some(window) = self.window(n) {
            let at = window
                .tabs
                .iter()
                .position(|o| *o == window.active)
                .map_or(window.tabs.len(), |i| i + 1);
            window.tabs.insert(at, t);
        }
        if is_front || self.front(n).is_none() {
            self.choose(n, t);
        } else {
            self.draw(n);
        }
        t
    }

    /// Open an address, or the page for new tabs, and give the focus to what makes sense.
    pub fn open(&mut self, n: u64, url: Option<&str>, seat: &str) -> u64 {
        let t = self.open_tab(n, true);
        match url {
            Some(url) => {
                self.go(t, url);
                self.focus_page(t, seat);
            }
            None => self.focus_address(n, seat),
        }
        t
    }

    fn choose(&mut self, n: u64, t: u64) {
        let Some(window) = self.window(n) else {
            return;
        };
        let old = std::mem::replace(&mut window.active, t);
        (window.typed, window.finding) = (None, None);
        window.guesses.clear();
        window.is_addressing = false;
        if old != t {
            self.view(
                old,
                "view_set_has_system_focus",
                record! { has_system_focus: false },
            );
            self.see(old);
        }
        // It was open the last time, or was there when the engine crashed.
        let waits = self
            .tabs
            .get(&t)
            .filter(|tab| tab.is_ours() && !tab.is_history() && !address::is_blank(&tab.url));
        if let Some(url) = waits.map(|tab| tab.url.clone()) {
            self.go(t, &url);
        }
        self.see(t);
        self.draw(n);
    }

    /// Tell the page whether anyone can see it.
    fn see(&self, t: u64) {
        let Some(tab) = self.tabs.get(&t) else {
            return;
        };
        let is_front = self.at(tab.window).is_some_and(|w| w.active == t);
        let is_seen = is_front && !self.at(tab.window).is_some_and(|w| w.is_small);
        self.view(
            t,
            "view_set_current_tab_of_window",
            record! { current_tab_of_window: is_front },
        );
        self.view(
            t,
            "view_set_system_visibility_state",
            record! { visibility_state: if is_seen { "visible" } else { "hidden" } },
        );
    }

    fn fit(&self, t: u64) {
        let Some(window) = self.tabs.get(&t).and_then(|tab| self.at(tab.window)) else {
            return;
        };
        let side = |side: f64| (side * window.ratio).round() as i32;
        let (width, height) = (side(window.space.0), side(window.space.1));
        if width > 0 && height > 0 {
            self.view(t, "view_set_viewport", record! { size: record! { width: width, height: height }, device_pixel_ratio: window.ratio });
        }
    }

    /// The page of the engine for a tab, which may be new
    fn need_view(&mut self, t: u64) -> bool {
        let Some(tab) = self.tabs.get(&t) else {
            return false;
        };
        if tab.view.is_some() {
            return true;
        }
        let window = self.at(tab.window);
        let (is_private, ratio) = window.map_or((false, 1.0), |w| (w.is_private, w.ratio));
        let request = record! {
            is_private: if is_private { "Yes" } else { "No" },
            device_pixel_ratio: ratio,
            maximum_frames_per_second: 60.0,
            system_theme: theme::theme(self.look.is_dark, self.look.accent),
            is_tab: true,
        };
        let answer = self
            .engine
            .as_ref()
            .and_then(|e| e.ask("create_view", record! { request: request }));
        let Some(answer) = answer else {
            return false;
        };
        self.adopt(t, answer.get("view_id").id(), None);
        true
    }

    /// Show a page that the engine has already.
    fn adopt(&mut self, t: u64, view: u64, state: Option<&Value>) {
        let Some(tab) = self.tabs.get_mut(&t) else {
            return self.tell("destroy_view", record! { view_id: view });
        };
        tab.view = Some(view);
        if let Some(state) = state {
            tab.learn(state);
        }
        self.view(
            t,
            "view_set_presents_from_cpu_memory",
            record! { presents_from_cpu_memory: true },
        );
        self.fit(t);
        self.see(t);
    }

    pub fn go(&mut self, t: u64, url: &str) {
        let Some(tab) = self.tabs.get_mut(&t) else {
            return;
        };
        let n = tab.window;
        if url == HISTORY {
            if tab.view.is_some() {
                let t = self.open_tab(n, true);
                return self.go(t, url);
            }
            url.clone_into(&mut tab.url);
        } else {
            if tab.view.is_none() {
                url.clone_into(&mut tab.url);
                tab.title.clear();
            }
            if self.need_view(t) {
                self.view(
                    t,
                    "view_load",
                    record! { url: Some(url), history_behavior: "auto" },
                );
            }
        }
        if let Some(window) = self.window(n) {
            window.typed = None;
            window.guesses.clear();
        }
        self.draw(n);
    }

    /// A tab for a page that another one has opened
    fn beside(&mut self, source: Option<u64>, is_private: bool, is_front: bool) -> u64 {
        let of_source = source
            .and_then(|view| self.tab_of(view))
            .map(|t| self.tabs[&t].window);
        let fits = |n: &u64| self.at(*n).is_some_and(|w| w.is_private == is_private);
        let last = || {
            self.windows
                .iter()
                .rev()
                .find(|(_, w)| w.is_private == is_private)
                .map(|(n, _)| *n)
        };
        let found = of_source.filter(fits).or_else(last);
        match found {
            Some(n) => self.open_tab(n, is_front),
            None => {
                let n = self.open_window(is_private);
                self.open_tab(n, true)
            }
        }
    }

    /// Ask the page first, as someone may have typed something there.
    fn close_tab(&mut self, t: u64) {
        match self.tabs.get(&t) {
            Some(tab)
                if tab.view.is_some() && !tab.asks.iter().any(|a| matches!(a, Ask::Crashed)) =>
            {
                self.view(t, "view_request_close", record! {});
            }
            Some(_) => self.drop_tab(t),
            None => {}
        }
    }

    fn drop_tab(&mut self, t: u64) {
        let Some(tab) = self.tabs.remove(&t) else {
            return;
        };
        if let Some(view) = tab.view {
            self.tell("destroy_view", record! { view_id: view });
        }
        if let Some(icon) = tab.icon {
            self.out.lock().forget(icon);
        }
        let n = tab.window;
        self.page(|page| {
            page.remove("view", &format!("page-{t}"));
            if tab.has_picture {
                page.remove("buffer", &format!("pixels-{t}"));
            }
            if tab.cursor.is_some() {
                page.remove("buffer", &format!("pointer-{t}"));
            }
            if tab.picking.is_some() {
                page.remove("popup", &format!("pick-{t}"));
            }
        });
        if self.picking == Some(t) {
            self.picking = None;
            self.page(|page| page.remove("file-dialog", "pick"));
        }
        let is_kept = !address::is_blank(&tab.url) && !self.at(n).is_some_and(|w| w.is_private);
        if is_kept {
            self.closed.push(Mark {
                url: tab.url,
                title: tab.title,
            });
            let more = self.closed.len().saturating_sub(30);
            self.closed.drain(..more);
        }
        self.is_changed = true;
        let Some(window) = self.window(n) else {
            return;
        };
        let at = window.tabs.iter().position(|o| *o == t).unwrap_or(0);
        window.tabs.retain(|o| *o != t);
        if window.tabs.is_empty() {
            return self.drop_window(n);
        }
        if window.active == t {
            let next = window.tabs[at.min(window.tabs.len() - 1)];
            self.choose(n, next);
            self.focus_page(next, "");
        } else {
            self.draw(n);
        }
    }

    fn close_window(&mut self, n: u64) {
        let Some(window) = self.window(n) else {
            return;
        };
        window.is_closing = true;
        for t in window.tabs.clone() {
            self.close_tab(t);
        }
    }

    fn drop_window(&mut self, n: u64) {
        let is_private = self.at(n).is_some_and(|w| w.is_private);
        self.windows.retain(|(id, _)| *id != n);
        self.page(|page| {
            page.remove("menu", &format!("bar-{n}"));
            page.remove("app-window", &format!("w-{n}"));
        });
        if is_private && !self.windows.iter().any(|(_, w)| w.is_private) {
            // Nothing of it stays, also not in memory.
            self.tell("reset_private_browsing_session", record! {});
        }
        if self.is_quitting
            && let Some((n, _)) = self.windows.last()
        {
            let n = *n;
            self.close_window(n);
        }
    }

    /// The pages of windows that aren't private, to open them again
    fn keep(&mut self) {
        let windows = self.windows.iter().filter(|(_, w)| !w.is_private);
        let mark = |t: &u64| {
            let tab = self
                .tabs
                .get(t)
                .filter(|tab| !address::is_blank(&tab.url))?;
            Some(Mark {
                url: tab.url.clone(),
                title: tab.title.clone(),
            })
        };
        let open: Vec<Vec<Mark>> = windows
            .map(|(_, w)| w.tabs.iter().filter_map(mark).collect())
            .filter(|w: &Vec<_>| !w.is_empty())
            .collect();
        if !open.is_empty() && !self.is_quitting {
            self.places.keep_open(&open);
        }
    }

    /// From time to time. Returns when to come back.
    pub fn tick(&mut self) -> Duration {
        if std::mem::take(&mut self.is_changed) {
            self.keep();
        }
        Duration::from_secs(3)
    }

    fn restore(&mut self, n: u64, seat: &str) {
        let before = std::mem::take(&mut self.places.before);
        let old = self
            .front(n)
            .filter(|t| self.tabs[t].is_ours() && address::is_blank(&self.tabs[t].url));
        for (i, tabs) in before.into_iter().enumerate() {
            let n = if i == 0 { n } else { self.open_window(false) };
            let mut first = None;
            for mark in tabs {
                let t = self.id();
                let tab = Tab {
                    url: mark.url,
                    title: mark.title,
                    ..Tab::new(n)
                };
                self.tabs.insert(t, tab);
                self.page(|page| {
                    page.patch_with("view", &format!("pages-{n}"), |page| draw::page(t, page))
                });
                if let Some(window) = self.window(n) {
                    window.tabs.push(t);
                }
                first = first.or(Some(t));
            }
            if let Some(first) = first {
                self.choose(n, first);
                self.focus_page(first, seat);
            }
        }
        if let Some(old) = old {
            self.drop_tab(old);
        }
    }

    // What is shown

    pub fn draw(&mut self, n: u64) {
        let Some(at) = self.windows.iter().position(|(id, _)| *id == n) else {
            return;
        };
        let mut parts = std::mem::take(&mut self.windows[at].1.parts);
        self.page(|page| draw::all(self, n, &mut parts, page));
        self.windows[at].1.parts = parts;
        self.is_changed = true;
    }

    fn draw_all(&mut self) {
        for n in self.windows.iter().map(|(n, _)| *n).collect::<Vec<_>>() {
            self.draw(n);
        }
    }

    fn draw_tab(&mut self, t: u64) {
        if let Some(n) = self.tabs.get(&t).map(|tab| tab.window) {
            self.draw(n);
        }
    }

    fn focus_page(&mut self, t: u64, seat: &str) {
        let Some(tab) = self.tabs.get(&t) else {
            return;
        };
        let n = tab.window;
        let id = match tab.asks.front() {
            Some(ask) if !ask.fields().is_empty() => format!("field-0-{t}"),
            Some(_) => format!("card-{t}"),
            None if tab.is_history() => format!("sought-{n}"),
            None if tab.is_ours() && address::is_blank(&tab.url) => {
                return self.focus_address(n, seat);
            }
            None => format!("page-{t}"),
        };
        if let Some(window) = self.window(n) {
            window.is_addressing = false;
        }
        self.page(|page| page.focus(&id, seat));
    }

    fn focus_address(&mut self, n: u64, seat: &str) {
        let id = format!("address-{n}");
        let Some(window) = self.window(n) else {
            return;
        };
        window.is_addressing = true;
        let mut all = vec![val("by", "all")];
        all.extend((!seat.is_empty()).then(|| val("seat", seat)));
        self.page(|page| page.focus(&id, seat));
        self.page(|page| page.message("select", &id, &all));
    }

    // The address field

    /// What could be meant. The first one is what Enter does.
    fn guess(&mut self, n: u64) {
        let Some(typed) = self.at(n).and_then(|w| w.typed.clone()) else {
            return;
        };
        let mut guesses = Vec::new();
        if !typed.trim().is_empty() {
            guesses.push(match address::meant(&typed) {
                Some(url) => Guess {
                    icon: "sf:globe fd:applications-internet",
                    label: address::show(&url),
                    note: "Go there".into(),
                    url,
                },
                None => Guess {
                    icon: "sf:magnifyingglass fd:system-search",
                    label: typed.trim().to_owned(),
                    note: format!("Search with {}", self.search),
                    url: address::search(&self.search, &typed),
                },
            });
            for mark in self.places.suggest(&typed, 6) {
                if guesses
                    .iter()
                    .all(|g| address::show(&g.url) != address::show(&mark.url))
                {
                    let is_marked = self.places.is_marked(&mark.url);
                    let icon = if is_marked {
                        "sf:star.fill fd:starred"
                    } else {
                        "sf:clock fd:document-open-recent"
                    };
                    let label = if mark.title.is_empty() {
                        address::show(&mark.url)
                    } else {
                        mark.title
                    };
                    guesses.push(Guess {
                        icon,
                        label,
                        note: address::show(&mark.url),
                        url: mark.url,
                    });
                }
            }
        }
        let is_private = self.at(n).is_some_and(|w| w.is_private);
        // What is typed there goes to nobody until it is sent.
        if self.suggests
            && !is_private
            && address::meant(&typed).is_none()
            && typed.trim().len() > 1
        {
            let id = self.id();
            if let Some((old, _)) = self.guessing.replace((id, n)) {
                self.tell("stop_request", record! { request_id: old });
            }
            let query = typed.trim();
            self.tell("fetch_search_suggestions", record! { request_id: id, engine_name: self.search.as_str(), query: query, is_private: "No" });
        }
        let is_new = self.at(n).is_some_and(|w| w.guesses.is_empty()) && !guesses.is_empty();
        if let Some(window) = self.window(n) {
            (window.guesses, window.guess) = (guesses, 0);
        }
        if is_new {
            for name in ["body", "address-box"] {
                self.request(
                    "measure",
                    &format!("{name}-{n}"),
                    &[],
                    Asked::Place(n, name),
                );
            }
        }
        self.draw(n);
    }

    /// The search engine has answered.
    fn suggested(&mut self, value: &Value) {
        let Some((_, n)) = self
            .guessing
            .take_if(|(id, _)| *id == value.get("request_id").id())
        else {
            return;
        };
        let search = self.search.clone();
        let Value::Bytes(body) = value.get("body") else {
            return;
        };
        let body: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
        let Some(window) = self.window(n).filter(|w| !w.guesses.is_empty()) else {
            return;
        };
        let words = body[1]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|w| w.as_str());
        for word in words.take(5) {
            let label = byo_kit::out::clean(word, 200);
            if window.guesses.iter().all(|g| g.label != label) {
                let url = address::search(&search, &label);
                window.guesses.push(Guess {
                    icon: "sf:magnifyingglass fd:system-search",
                    label,
                    note: String::new(),
                    url,
                });
            }
        }
        self.draw(n);
    }

    fn take(&mut self, n: u64, at: usize, seat: &str) {
        let url = self
            .at(n)
            .and_then(|w| w.guesses.get(at))
            .map(|g| g.url.clone());
        let (Some(url), Some(t)) = (url, self.front(n)) else {
            return;
        };
        self.view(
            t,
            "view_set_next_history_visit_transition",
            record! { transition: "Omnibox" },
        );
        self.go(t, &url);
        self.focus_page(t, seat);
    }

    /// Put back what was there, as if nobody had typed anything.
    fn leave_address(&mut self, n: u64) {
        let Some(window) = self.window(n) else {
            return;
        };
        window.guesses.clear();
        if let Some(typed) = window.typed.take() {
            // The field only takes what is new.
            let id = format!("address-{n}");
            self.page(|page| page.patch("text-field", &id, &[val("value", typed)]));
            if let Some(window) = self.window(n) {
                window.parts.bar.clear();
                window.address = "\u{0}".into();
            }
        }
        self.draw(n);
    }

    // What can be done, from menus, buttons and keys

    /// Returns whether there is such a thing.
    pub fn act(&mut self, n: u64, name: &str, seat: &str) -> bool {
        let front = self.front(n);
        let is_private = self.at(n).is_some_and(|w| w.is_private);
        // Menus are also for the address, if that has the focus.
        let field = self
            .at(n)
            .filter(|w| w.is_addressing)
            .map(|_| format!("address-{n}"));
        let edit = |verb: &str, props: &[Prop]| {
            let mut props = props.to_vec();
            props.extend((!seat.is_empty()).then(|| val("seat", seat)));
            if let Some(id) = &field {
                self.page(|page| page.message(verb, id, &props));
            }
            field.is_some()
        };
        match name {
            "new-tab" => drop(self.open(n, None, seat)),
            "new-window" | "private" => {
                let n = self.open_window(name == "private");
                self.open(n, None, seat);
            }
            "open-file" => {
                let props = [
                    val("mode", "open"),
                    val("parent", format!("w-{n}")),
                    val(
                        "filters",
                        "Pages and pictures:*.html *.htm *.xhtml *.svg *.png *.jpg *.gif *.webp *.pdf *.txt;All:*",
                    ),
                ];
                self.page(|page| page.put("file-dialog", &format!("file-{n}"), &props));
            }
            "address" => self.focus_address(n, seat),
            "close-tab" => {
                if let Some(t) = front {
                    self.close_tab(t);
                }
            }
            "close" => self.close_window(n),
            "reopen" => {
                if let Some(mark) = self.closed.pop() {
                    self.open(n, Some(&mark.url), seat);
                }
            }
            "restore" => self.restore(n, seat),
            "next-tab" | "previous-tab" => {
                let Some(window) = self.at(n) else {
                    return true;
                };
                let count = window.tabs.len();
                let at = window
                    .tabs
                    .iter()
                    .position(|t| *t == window.active)
                    .unwrap_or(0);
                let step = if name == "next-tab" { 1 } else { count - 1 };
                let t = window.tabs[(at + step) % count];
                self.choose(n, t);
                self.focus_page(t, seat);
            }
            "find" => {
                if let Some(window) = self.window(n) {
                    window.finding.get_or_insert_default();
                    self.draw(n);
                    let mut all = vec![val("by", "all")];
                    all.extend((!seat.is_empty()).then(|| val("seat", seat)));
                    self.page(|page| page.focus(&format!("find-{n}"), seat));
                    self.page(|page| page.message("select", &format!("find-{n}"), &all));
                }
            }
            "find-end" => {
                if let Some(window) = self.window(n) {
                    window.finding = None;
                }
                if let Some(t) = front {
                    self.view(t, "view_find_in_page_end", record! {});
                    self.focus_page(t, seat);
                }
                self.draw(n);
            }
            "mark" => {
                let page = front
                    .and_then(|t| self.tabs.get(&t))
                    .filter(|tab| !address::is_blank(&tab.url) && !tab.is_history());
                if let Some((url, title)) = page.map(|tab| (tab.url.clone(), tab.title.clone())) {
                    self.places.toggle(&url, &title);
                    self.draw_all();
                }
            }
            "history" if !is_private => {
                if let Some(t) = front {
                    self.go(t, HISTORY);
                    if let Some(t) = self.front(n) {
                        self.focus_page(t, seat);
                    }
                }
            }
            "history" => {}
            "forget" => {
                self.places.forget_since(0);
                self.draw_all();
            }
            "full" => {
                let message = if self.at(n).is_some_and(|w| w.is_full) {
                    "unfullscreen"
                } else {
                    "fullscreen"
                };
                self.page(|page| page.message(message, &format!("w-{n}"), &[]));
            }
            "toolbar" => {
                let seat: Vec<Prop> = (!seat.is_empty())
                    .then(|| val("seat", seat))
                    .into_iter()
                    .collect();
                self.page(|page| page.message("customize", &format!("bar-top-{n}"), &seat));
            }
            "downloads" => self.show_folder(&downloads()),
            "suggest" | "popups" | "scripts" => {
                let is_on = match name {
                    "suggest" => &mut self.suggests,
                    "popups" => &mut self.blocks_popups,
                    _ => &mut self.has_scripts,
                };
                *is_on = !*is_on;
                let value = [val("value", is_on.to_string()), val("type", "bool")];
                self.page(|page| page.message("set", name, &value));
                self.apply();
                self.draw_all();
            }
            "again" => self.again(),
            "fetch" => {
                if !std::mem::replace(&mut self.is_fetching, true) {
                    (self.fetch)();
                    let props = [
                        val("title", "Ladybird"),
                        val("status", "The engine of the browser"),
                        val("app-id", APP),
                        val("icon", "sf:arrow.down.circle fd:folder-download"),
                    ];
                    self.page(|page| page.put("task", "fetching", &props));
                }
                self.draw_all();
            }
            "undo" | "redo" | "cut" | "copy" | "paste" if edit(name, &[]) => {}
            "paste-plain" if edit("paste", &[flag("plain")]) => {}
            "select-all" if edit("select", &[val("by", "all")]) => {}
            _ => {
                let Some(t) = front else {
                    return false;
                };
                return self.act_on(t, name, seat);
            }
        }
        true
    }

    /// Something for the page itself
    fn act_on(&mut self, t: u64, name: &str, seat: &str) -> bool {
        if let Some(engine) = name
            .strip_prefix("with-")
            .and_then(|i| address::ENGINES.get(i.parse::<usize>().ok()?))
        {
            engine.0.clone_into(&mut self.search);
            self.page(|page| page.message("set", "search", &[val("value", engine.0)]));
            self.draw_all();
            return true;
        }
        let place =
            |name: &str, list: &[Mark]| Some(list.get(name.parse::<usize>().ok()?)?.url.clone());
        let marked = name
            .strip_prefix("go-")
            .and_then(|i| place(i, &self.places.marks));
        if let Some(url) = marked {
            self.go(t, &url);
            self.focus_page(t, seat);
            return true;
        }
        let (message, values) = match name {
            "back" => ("view_traverse_the_history_by_delta", record! { delta: -1 }),
            "forward" => ("view_traverse_the_history_by_delta", record! { delta: 1 }),
            "reload" => ("view_reload", record! { bypass_cache: "No" }),
            "reload-all" => ("view_reload", record! { bypass_cache: "Yes" }),
            "stop" => ("view_stop_loading", record! {}),
            "zoom-in" => ("view_zoom_in", record! {}),
            "zoom-out" => ("view_zoom_out", record! {}),
            "zoom-none" => ("view_reset_zoom", record! {}),
            "undo" => ("view_undo", record! {}),
            "redo" => ("view_redo", record! {}),
            "cut" => ("view_cut_selection", record! {}),
            "copy" => ("view_copy_selection", record! {}),
            "paste" => ("view_paste", record! { paste_mode: "AllMimeTypes" }),
            "paste-plain" => ("view_paste", record! { paste_mode: "PlainTextOnly" }),
            "select-all" => ("view_select_all", record! {}),
            "find-next" => ("view_find_in_page_next_match", record! {}),
            "find-previous" => ("view_find_in_page_previous_match", record! {}),
            "source" => ("view_get_source", record! {}),
            "mute" => ("view_toggle_page_mute_state", record! {}),
            "fill" => {
                self.fill(t, seat);
                return true;
            }
            _ => return false,
        };
        // Nobody sees a page that has none.
        self.view(t, message, values);
        true
    }

    /// The engine is there now, or not.
    pub fn fetched(&mut self, result: Result<(), String>) {
        self.is_fetching = false;
        self.page(|page| page.remove("task", "fetching"));
        match result {
            Ok(()) => self.again(),
            Err(error) => {
                self.trouble = Some(error);
                self.draw_all();
            }
        }
    }

    fn again(&mut self) {
        self.crashes.clear();
        self.start();
        let fronts: Vec<(u64, u64)> = self.windows.iter().map(|(n, w)| (*n, w.active)).collect();
        for (n, t) in fronts {
            self.choose(n, t);
        }
    }

    fn apply(&self) {
        self.tell("set_blocks_pop_ups", record! { blocks: self.blocks_popups });
        self.tell(
            "set_scripting_enabled",
            record! { enabled: self.has_scripts },
        );
    }

    // Passwords

    /// Look for those of this website.
    fn fill(&mut self, t: u64, seat: &str) {
        let Some(tab) = self.tabs.get(&t).filter(|tab| tab.view.is_some()) else {
            return;
        };
        let window = format!("{}:w-{}", self.client, tab.window);
        let site = address::site(&tab.url).to_owned();
        let props = [val("parent", window), val("who", "Browser")];
        tracing::debug!("looking for passwords of {site}");
        self.request(
            "unlock",
            "passwords:all",
            &props,
            Asked::Unlock(t, seat.to_owned()),
        );
    }

    fn found(&mut self, t: u64, props: &[Prop], seat: &str) {
        let Some(url) = self.tabs.get(&t).map(|tab| tab.url.clone()) else {
            return;
        };
        let [ids, titles, names, urls] =
            ["ids", "titles", "usernames", "urls"].map(|name| lines(props, name));
        let all = ids.iter().zip(&titles).zip(names.iter().zip(&urls));
        let fits =
            all.filter(|((id, _), (_, entry))| !id.is_empty() && address::is_for(entry, &url));
        let entry = |((id, title), (name, _)): ((&&str, &&str), (&&str, &&str))| Entry {
            id: (*id).into(),
            name: (*name).into(),
            title: (*title).into(),
        };
        self.entries = fits.map(entry).collect();
        match self.entries.len() {
            0 => self.wonder(
                t,
                Ask::Note(format!("There are none for {}.", address::site(&url))),
            ),
            1 => self.use_entry(t, 0),
            _ => {
                let mut at = vec![val("at", format!("spot-{t}"))];
                at.extend((!seat.is_empty()).then(|| val("seat", seat)));
                self.put_spot_at_caret(t);
                self.page(|page| {
                    page.put_with("popup", &format!("entries-{t}"), &at, |page| {
                        for (i, entry) in self.entries.iter().enumerate() {
                            let label = if entry.name.is_empty() {
                                &entry.title
                            } else {
                                &entry.name
                            };
                            page.put(
                                "menu-item",
                                &format!("entry-{i}-{t}"),
                                &[val("label", &**label)],
                            );
                        }
                    });
                });
            }
        }
    }

    fn use_entry(&mut self, t: u64, at: usize) {
        let Some(tab) = self.tabs.get(&t) else {
            return;
        };
        let Some(Entry { id, name, .. }) = self.entries.get(at) else {
            return;
        };
        if tab.is_secret() {
            let props = [val("id", &**id), val("field", "password")];
            let asked = Asked::Secret(t, tab.url.clone());
            return self.request("secret", "passwords:all", &props, asked);
        }
        if !tab.takes_text() {
            return self.wonder(
                t,
                Ask::Note("Click into the field for the name or the password first.".into()),
            );
        }
        // It takes the place of what was there. The password goes into the next field, if that is for one.
        self.view(t, "view_select_all", record! {});
        self.type_text(t, name, 0, 0);
        for is_down in [true, false] {
            let tab_key = [val("key", "Tab"), val("code", "Tab")];
            let id = self.next + 1;
            self.view(
                t,
                "view_enqueue_key_event",
                record! { input_id: id, event: keys::key(is_down, &tab_key) },
            );
            self.next = id;
        }
        let entry = id.clone();
        if let Some(tab) = self.tabs.get_mut(&t) {
            tab.filling = Some(Filling {
                entry,
                since: Instant::now(),
            });
        }
    }

    /// Goes on once the field for the password has the focus.
    fn go_on_filling(&mut self, t: u64) {
        let Some(tab) = self.tabs.get_mut(&t) else {
            return;
        };
        if tab
            .filling
            .as_ref()
            .is_some_and(|f| f.since.elapsed() > Duration::from_secs(2))
        {
            tab.filling = None;
        }
        if tab.is_secret()
            && let Some(filling) = tab.filling.take()
        {
            let props = [val("id", filling.entry), val("field", "password")];
            let asked = Asked::Secret(t, tab.url.clone());
            self.request("secret", "passwords:all", &props, asked);
        }
    }

    fn type_text(&self, t: u64, text: &str, before: i32, after: i32) {
        self.view(
            t,
            "view_commit_text_from_input_method",
            record! { text: text, replacement_start: -before, replacement_length: before + after },
        );
    }

    // Asking others

    fn request(&mut self, kind: &str, target: &str, props: &[Prop], asked: Asked) {
        let seq = self.id();
        self.asked.insert(seq, asked);
        self.out.batch(|em| em.request(kind, seq, target, props));
    }

    fn answered(&mut self, asked: Asked, props: &[Prop]) {
        let error = get(props, "error");
        match asked {
            Asked::Place(n, name) => {
                let side = |name| number(props, name).unwrap_or(0.0);
                let (x, width) = (side("x"), side("width"));
                let Some(window) = self.window(n) else {
                    return;
                };
                let (left, all) = window.field.unwrap_or_default();
                window.field = Some(match name {
                    // The first one says where the window is.
                    "body" => (x, 0.0),
                    _ if all == 0.0 => (x - left, width),
                    _ => return,
                });
                self.draw(n);
            }
            Asked::Copied { request } => {
                let text = copied(props)
                    .map(|d| String::from_utf8_lossy(&d).into_owned())
                    .unwrap_or_default();
                self.tell(
                    "answer_clipboard_text",
                    record! { request_id: request, text: text },
                );
            }
            Asked::CopiedItem {
                request,
                owner,
                left,
                kind,
                mut found,
            } => {
                if let Some(data) = copied(props) {
                    found.push(representation(kind, data));
                }
                self.read_copied(request, owner, left, found);
            }
            Asked::Unlock(t, seat) => {
                if error.is_some_and(|e| e != "cancelled") {
                    return self.wonder(t, Ask::Note("The app for passwords isn’t there.".into()));
                }
                let Some(tab) = self.tabs.get(&t).filter(|_| error.is_none()) else {
                    return;
                };
                // The part that all of its hosts have, such as `example` of `login.example.org`
                let site = address::site(&tab.url)
                    .split(':')
                    .next()
                    .unwrap_or_default()
                    .to_owned();
                let words: Vec<&str> = site.split('.').collect();
                let word = words[words.len().saturating_sub(2)..].join(".");
                let vault = get(props, "vault").map(|v| val("vault", v));
                let props: Vec<Prop> = vault
                    .into_iter()
                    .chain([val("text", word), val("with", "password")])
                    .collect();
                self.request("entries", "passwords:all", &props, Asked::Entries(t, seat));
            }
            Asked::Entries(t, seat) => self.found(t, props, &seat),
            Asked::Secret(t, url) => {
                let text = get(props, "text").unwrap_or_default();
                // The page may be another one by now.
                let is_same = self.tabs.get(&t).is_some_and(|tab| {
                    tab.is_secret() && address::parts(&tab.url) == address::parts(&url)
                });
                if is_same && !text.is_empty() {
                    self.view(t, "view_select_all", record! {});
                    self.type_text(t, text, 0, 0);
                }
            }
            Asked::Opened(Some(request)) => self.tell(
                "external_url_launched",
                record! { request_id: request, launched: error.is_none() },
            ),
            Asked::Opened(None) => {}
        }
    }

    fn show_folder(&mut self, path: &Path) {
        self.open_outside(&[val("paths", path.to_string_lossy())], None);
    }

    fn open_outside(&mut self, props: &[Prop], request: Option<u64>) {
        match self.opener.clone() {
            Some(opener) => self.request("open", &opener, props, Asked::Opened(request)),
            None => self.answered(Asked::Opened(request), &[val("error", "unhandled")]),
        }
    }

    // The clipboard

    fn copy(&mut self, items: Vec<(String, Vec<u8>)>, is_primary: bool, seat: &str) {
        self.uncopy(is_primary);
        if items.is_empty() {
            return;
        }
        let id = format!("copied-{}", self.id());
        let types: Vec<&str> = items.iter().map(|(kind, _)| kind.as_str()).collect();
        let mut props = vec![val("types", types.join(",")), val("seat", seat)];
        if is_primary {
            props.push(flag("primary"));
        }
        self.out.batch(|em| em.upsert("clipboard", &id, &props));
        self.copies.push(Copy {
            id,
            seat: seat.to_owned(),
            items,
            is_primary,
        });
    }

    fn uncopy(&mut self, is_primary: bool) {
        if let Some(at) = self.copies.iter().position(|c| c.is_primary == is_primary) {
            let old = self.copies.remove(at);
            self.out.batch(|em| em.destroy("clipboard", &old.id));
        }
    }

    /// Someone wants what a page has copied.
    fn paste(&mut self, id: &str, props: &[Prop]) -> Vec<Prop> {
        let error = |what: &str| vec![val("error", what)];
        let Some(copy) = self.copies.iter().find(|c| c.id == id) else {
            return error("failed");
        };
        let kinds: Vec<&str> = copy.items.iter().map(|(kind, _)| kind.as_str()).collect();
        let chosen = byo::mime::choose(&kinds, get(props, "type").unwrap_or("*/*"));
        let Some((kind, data)) = chosen.and_then(|kind| copy.items.iter().find(|(k, _)| k == kind))
        else {
            return error("no-such-type");
        };
        let mut answer = vec![val("type", &**kind)];
        if data.len() <= INLINE || has(props, "inline") {
            answer.push(
                match std::str::from_utf8(data)
                    .ok()
                    .filter(|_| kind.starts_with("text/"))
                {
                    Some(text) => val("text", text),
                    None => val("data", BASE64.encode(data)),
                },
            );
            return answer;
        }
        let file = byo::memory::anonymous().and_then(|mut file| {
            std::io::Write::write_all(&mut file, data)?;
            Ok(file)
        });
        let Ok(file) = file else {
            return error("failed");
        };
        answer.push(val("path", byo::memory::path_of(&file)));
        // They open it at once.
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(5));
            drop(file);
        });
        answer
    }

    /// Read what someone else has copied, one type after the other.
    fn read_copied(
        &mut self,
        request: u64,
        owner: String,
        mut left: Vec<&'static str>,
        found: Vec<Value>,
    ) {
        let Some(kind) = left.pop() else {
            let item = record! { system_clipboard_representation: found };
            return self.tell(
                "answer_clipboard_item",
                record! { request_id: request, item: item },
            );
        };
        let target = owner.clone();
        self.request(
            "paste",
            &target,
            &[val("type", kind)],
            Asked::CopiedItem {
                request,
                owner,
                left,
                kind,
                found,
            },
        );
    }

    // What the engine says

    fn wonder(&mut self, t: u64, ask: Ask) {
        let Some(tab) = self.tabs.get_mut(&t) else {
            return;
        };
        tab.asks.push_back(ask);
        let (n, is_first) = (tab.window, tab.asks.len() == 1);
        self.draw(n);
        if is_first && self.front(n) == Some(t) {
            self.focus_page(t, "");
        }
    }

    /// Someone has pressed a button of the card in front of a page.
    fn decide(&mut self, t: u64, button: &str, seat: &str) {
        let Some(tab) = self.tabs.get_mut(&t) else {
            return;
        };
        let Some(ask) = tab.asks.pop_front() else {
            return;
        };
        let typed = std::mem::take(&mut tab.typed);
        let fields = ask
            .fields()
            .into_iter()
            .enumerate()
            .map(|(i, (_, value, _))| typed.get(&i).cloned().unwrap_or(value));
        let fields: Vec<String> = fields.collect();
        match (&ask, button) {
            (Ask::Crashed, "yes") => self.view(t, "view_reload", record! { bypass_cache: "No" }),
            (Ask::Crashed, _) => return self.drop_tab(t),
            (Ask::Leave(_), "no") => {
                self.is_quitting = false;
                for (_, window) in &mut self.windows {
                    window.is_closing = false;
                }
            }
            _ => {}
        }
        if let Some((name, values)) = ask.answer(button, &fields) {
            self.view(t, name, values);
        }
        self.draw_tab(t);
        self.focus_page(t, seat);
    }

    pub fn heard(&mut self, name: &str, value: &Value) {
        let view = value.get("view_id").id();
        if name.starts_with("view_") {
            match self.tab_of(view) {
                Some(t) => self.page_says(t, name, value),
                None if name == "view_present_backing_store" => {
                    let back = frames::Back {
                        page: value.get("page_id").id(),
                        id: value.get("bitmap_id").number() as i32,
                    };
                    self.give_back([back]);
                }
                None if name == "view_open_new_view" => self.tell(
                    "destroy_view",
                    record! { view_id: value.get("new_view_id").id() },
                ),
                None => self.refuse(view, name, value),
            }
            return;
        }
        let is_private = value.get("is_private").is("Yes");
        match name {
            "app_open_url_in_new_tab" | "app_open_navigation_in_new_tab" => {
                let source = value
                    .get("source_view_id")
                    .exists()
                    .then(|| value.get("source_view_id").id());
                let is_front = value.get("activate_tab").is("Yes");
                let t = self.beside(source, is_private, is_front);
                self.load(t, value);
                if is_front {
                    self.focus_page(t, "");
                }
            }
            "app_open_url_in_new_window" | "app_open_navigation_in_new_window" => {
                let n = self.open_window(is_private);
                let t = self.open_tab(n, true);
                self.load(t, value);
                self.focus_page(t, "");
            }
            "app_open_url_in_new_tab_from_notification" => {
                let t = self.beside(None, is_private, true);
                self.load(t, value);
            }
            "app_open_new_tab" | "app_open_new_window" | "app_open_urls_in_new_tabs" => {
                for url in value.get("urls").list() {
                    let t = self.beside(None, is_private, true);
                    self.go(t, &url.text());
                }
            }
            "app_open_view_in_new_tab" => {
                let source = value
                    .get("source_view_id")
                    .exists()
                    .then(|| value.get("source_view_id").id());
                let t = self.beside(source, is_private, value.get("activate_tab").is("Yes"));
                self.adopt(t, view, None);
            }
            "app_focus_view_from_notification" => {
                if let Some(t) = self.tab_of(view) {
                    self.show(t);
                }
            }
            "app_set_clipboard_text" => {
                let is_primary = value.get("type").is("Selection");
                let items = vec![(
                    "text/plain;charset=utf-8".to_owned(),
                    value.get("text").text().into_bytes(),
                )];
                self.copy(items, is_primary, "compositor:seat");
            }
            "app_insert_clipboard_item" => {
                let all = value
                    .get("item")
                    .get("system_clipboard_representation")
                    .list();
                let data = |r: &Value| match r.get("data") {
                    Value::Variant(0, data) => match &**data {
                        Value::Bytes(bytes) => bytes.clone(),
                        other => other.text().into_bytes(),
                    },
                    file => match file.get("file_or_contents") {
                        Value::Variant(0, file) => match &**file {
                            Value::File(file) => read_all(file),
                            _ => Vec::new(),
                        },
                        other => match other {
                            Value::Variant(_, bytes) => match &**bytes {
                                Value::Bytes(bytes) => bytes.clone(),
                                _ => Vec::new(),
                            },
                            _ => Vec::new(),
                        },
                    },
                };
                let items = all.iter().map(|r| {
                    let kind = r.get("name").text();
                    let kind = if kind == "text/plain" {
                        "text/plain;charset=utf-8".into()
                    } else {
                        kind
                    };
                    (kind, data(r))
                });
                let items = items.collect();
                self.copy(items, false, "compositor:seat");
            }
            "app_read_clipboard_text" => self.read_text(value),
            "app_read_clipboard_item" => {
                let request = value.get("request_id").id();
                if let Some(own) = self.copies.iter().find(|c| !c.is_primary) {
                    let found = own
                        .items
                        .iter()
                        .map(|(kind, data)| {
                            representation(kind.split(';').next().unwrap_or(kind), data.clone())
                        })
                        .collect();
                    return self.read_copied(request, String::new(), Vec::new(), found);
                }
                match self.others.iter().rev().find(|o| !o.is_primary) {
                    Some(other) => {
                        let types = other.types.clone();
                        let left = COPIED
                            .into_iter()
                            .filter(|kind| byo::mime::choose(&types, kind).is_some())
                            .collect();
                        let owner = other.id.clone();
                        self.read_copied(request, owner, left, Vec::new());
                    }
                    None => self.read_copied(request, String::new(), Vec::new(), Vec::new()),
                }
            }
            "app_ask_user_for_download_path" => {
                let request = value.get("request_id").id();
                let path = PathBuf::from(value.get("file").text());
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let id = self.id();
                self.saving.insert(id, request);
                let mut props = vec![
                    val("mode", "save"),
                    val("name", name),
                    val("folder", downloads().to_string_lossy()),
                ];
                props.extend(
                    self.windows
                        .last()
                        .map(|(n, _)| val("parent", format!("w-{n}"))),
                );
                self.page(|page| page.put("file-dialog", &format!("save-{id}"), &props));
            }
            "app_display_error_dialog" => {
                let note = [
                    val("app", "Browser"),
                    val("app-id", APP),
                    val("summary", value.get("message").text()),
                ];
                self.page(|page| page.put("notification", "trouble", &note));
            }
            "download_added" | "download_updated" => self.download(value.get("download")),
            "download_removed" => self.forget_download(value.get("id").id()),
            "request_finished" => self.suggested(value),
            "notification_show" => self.notify(value),
            "notification_close" => {
                let id = value.get("id").id();
                if self.notes.remove(&id).is_some() {
                    self.page(|page| page.remove("notification", &format!("note-{id}")));
                }
            }
            "media_session_update" => self.media(value.get("state")),
            "external_url_resolve_handler" => {
                let request = value.get("request_id").id();
                // Only what is asked about first, in a card
                let handler = self.opener.is_some().then_some(request);
                self.tell("external_url_handler_resolved", record! { request_id: request, handler_id: handler, application_name: "another app", is_ladybird: false });
            }
            "external_url_launch" => {
                let request = value.get("request_id").id();
                self.open_outside(&[val("url", value.get("url").text())], Some(request));
            }
            "window_request" => {
                let id = value.get("request").get("id").id();
                self.tell(
                    "window_request_done",
                    record! { request_id: id, error: Some("Not supported") },
                );
            }
            "geolocation_request_position" => {
                let error = record! { type: "PositionUnavailable" };
                self.tell(
                    "geolocation_error",
                    record! { id: value.get("id").id(), error: error },
                );
            }
            "extension_history_search" => self.tell(
                "extension_history_search_done",
                record! { search_id: value.get("search").get("id").id() },
            ),
            "extension_install_prompt" => self.tell(
                "answer_extension_install",
                record! { request_id: value.get("prompt").get("request_id").id(), accepted: false },
            ),
            "extension_permission_prompt" => self.tell(
                "answer_extension_permission_prompt",
                record! { request_id: value.get("prompt").get("request_id").id(), accepted: false },
            ),
            "translator_detect_language" => self.tell(
                "translator_language_detected",
                record! { request_id: value.get("request_id").id() },
            ),
            _ => {}
        }
    }

    fn load(&mut self, t: u64, value: &Value) {
        let navigation = value.get("navigation");
        if !navigation.exists() {
            return self.go(t, &value.get("url").text());
        }
        if let Some(tab) = self.tabs.get_mut(&t) {
            tab.url = navigation.get("url").text();
        }
        if self.need_view(t) {
            self.view(
                t,
                "view_load_navigation",
                record! { navigation: navigation.clone() },
            );
        }
    }

    /// Bring a tab to the front, with its window.
    fn show(&mut self, t: u64) {
        let Some(n) = self.tabs.get(&t).map(|tab| tab.window) else {
            return;
        };
        self.choose(n, t);
        self.page(|page| page.message("activate", &format!("w-{n}"), &[]));
        self.focus_page(t, "");
    }

    fn give_back(&self, all: impl IntoIterator<Item = frames::Back>) {
        for back in all {
            self.tell(
                "release_backing_store",
                record! { page_id: back.page, bitmap_id: back.id },
            );
        }
    }

    fn read_text(&mut self, value: &Value) {
        let request = value.get("request_id").id();
        let is_primary = value.get("type").is("Selection");
        if let Some(own) = self.copies.iter().find(|c| c.is_primary == is_primary) {
            let text = own
                .items
                .iter()
                .find(|(kind, _)| kind.starts_with("text/plain"));
            let text = text
                .map(|(_, data)| String::from_utf8_lossy(data).into_owned())
                .unwrap_or_default();
            return self.tell(
                "answer_clipboard_text",
                record! { request_id: request, text: text },
            );
        }
        let other = self
            .others
            .iter()
            .rev()
            .find(|o| o.is_primary == is_primary)
            .map(|o| o.id.clone());
        match other {
            Some(owner) => self.request(
                "paste",
                &owner,
                &[val("type", "text/plain")],
                Asked::Copied { request },
            ),
            None => self.tell(
                "answer_clipboard_text",
                record! { request_id: request, text: "" },
            ),
        }
    }

    /// Whatever we don't do needs an answer, too, as something waits for that.
    fn refuse(&self, view: u64, name: &str, value: &Value) {
        let answer = value.get("answer_id").id();
        let (message, values) = match name {
            // Nobody sees them any more.
            "view_request_before_unload" => (
                "view_answer",
                record! { view_id: view, answer_id: answer, answer: true },
            ),
            "view_request_external_url_confirmation"
            | "view_request_paste_confirmation"
            | "view_request_security_key_prompt" => (
                "view_answer",
                record! { view_id: view, answer_id: answer, answer: false },
            ),
            "view_request_permission" => (
                "view_answer_permission_request",
                record! { view_id: view, answer_id: answer, outcome: "Dismissed" },
            ),
            "view_request_passkey_choice" => (
                "view_answer_passkey_choice",
                record! { view_id: view, answer_id: answer },
            ),
            "view_request_pin" => (
                "view_answer_pin",
                record! { view_id: view, answer_id: answer },
            ),
            "view_request_authentication" => (
                "view_authentication_closed",
                record! { view_id: view, request_id: value.get("request_id").id() },
            ),
            _ => return,
        };
        self.tell(message, values);
    }

    /// Something about a page that is open
    fn page_says(&mut self, t: u64, name: &str, value: &Value) {
        let text = |name: &str| value.get(name).text();
        let n = self.tabs[&t].window;
        let is_private = self.at(n).is_some_and(|w| w.is_private);
        let answer = value.get("answer_id").id();
        let Some(tab) = self.tabs.get_mut(&t) else {
            return;
        };
        match name {
            "view_install_backing_stores" => tab.frames.install(value),
            "view_add_backing_stores" => tab.frames.add(value),
            "view_retire_backing_stores" => tab.frames.retire(value),
            "view_present_backing_store" => {
                let back = tab.frames.present(value);
                self.give_back(back);
            }
            "view_accept_presented_backing_store" => self.show_frame(t, value.get("damage_rect")),
            "view_state_changed" => {
                let state = value.get("state");
                let old = (tab.takes_text(), tab.is_secret());
                let before = (
                    tab.url.clone(),
                    tab.title.clone(),
                    tab.is_loading,
                    tab.can_back,
                    tab.can_forward,
                    tab.is_muted,
                    tab.is_audible,
                    tab.zoom,
                );
                tab.learn(state);
                let after = (
                    tab.url.clone(),
                    tab.title.clone(),
                    tab.is_loading,
                    tab.can_back,
                    tab.can_forward,
                    tab.is_muted,
                    tab.is_audible,
                    tab.zoom,
                );
                let (takes_text, is_secret) = (tab.takes_text(), tab.is_secret());
                if old != (takes_text, is_secret) {
                    self.page(|page| {
                        page.patch(
                            "view",
                            &format!("page-{t}"),
                            &draw::input(takes_text, is_secret),
                        )
                    });
                }
                if before != after {
                    self.draw(n);
                }
                self.go_on_filling(t);
            }
            "view_visited_page" if !is_private => {
                let now = (self.now)();
                self.places.visit(&text("url"), &text("title"), now);
            }
            "view_visited_page_title_change" if !is_private => {
                self.places.rename(&text("url"), &text("title"))
            }
            "view_favicon_change" => {
                let picture = frames::picture(value.get("favicon"));
                let new = picture.map(|p| self.out.lock().upload(&p.shrink(32)));
                let old = self
                    .tabs
                    .get_mut(&t)
                    .and_then(|tab| std::mem::replace(&mut tab.icon, new));
                self.draw(n);
                if let Some(old) = old {
                    self.out.lock().forget(old);
                }
            }
            "view_link_hover" => {
                tab.hint = address::show(&byo_kit::uri::decode(&text("url")));
                self.draw(n);
            }
            "view_link_unhover" => {
                tab.hint.clear();
                self.draw(n);
            }
            "view_page_background_color_change" => {
                let color = value.get("color").id() as u32;
                tab.background = Some(color);
                let props = [val(
                    "background-color",
                    format!("#{:06x}", color & 0xff_ffff),
                )];
                self.page(|page| page.patch("view", &format!("page-{t}"), &props));
            }
            "view_cursor_change" => self.set_cursor(t, value.get("cursor")),
            "view_finish_handling_key_event" => {
                // The page didn't want it.
                if let Some((t, props)) = self.pressed.remove(&value.get("input_id").id())
                    && value.get("event").get("type").is("KeyDown")
                {
                    let seat = get(&props, "seat").unwrap_or_default().to_owned();
                    self.shortcut(self.tabs[&t].window, &props, &seat);
                }
            }
            "view_release_input" => drop(self.pressed.remove(&value.get("input_id").id())),
            "view_find_in_page" => {
                let total = value.get("total_match_count");
                tab.matches = total
                    .exists()
                    .then(|| (value.get("current_match_index").id(), total.id()));
                self.draw(n);
            }
            "view_request_alert" => self.wonder(t, Ask::Alert(text("message"))),
            "view_request_confirm" => self.wonder(t, Ask::Confirm(text("message"))),
            "view_request_prompt" => {
                self.wonder(t, Ask::Prompt(text("message"), text("default_value")))
            }
            "view_request_accept_dialog" => self.decide(t, "yes", ""),
            "view_request_dismiss_dialog" => self.decide(t, "no", ""),
            "view_request_before_unload" => {
                self.wonder(t, Ask::Leave(answer));
                self.show(t);
            }
            "view_request_external_url_confirmation" => self.wonder(
                t,
                Ask::Outside {
                    answer,
                    url: text("url"),
                },
            ),
            "view_request_paste_confirmation" => self.wonder(t, Ask::Paste(answer)),
            "view_cancel_paste_confirmation" => {
                self.withdraw(t, |ask| matches!(ask, Ask::Paste(_)))
            }
            "view_request_permission" => {
                let request = value.get("request").clone();
                self.view(
                    t,
                    "view_did_show_permission_prompt",
                    record! { request: request.clone() },
                );
                self.wonder(t, Ask::Permission { answer, request });
            }
            "view_cancel_permission_prompt" => {
                let name = value.get("request").get("name").text();
                self.withdraw(t, |ask| matches!(ask, Ask::Permission { request, .. } if request.get("name").text() == name));
            }
            "view_request_authentication" => self.wonder(
                t,
                Ask::Login {
                    request: value.get("request_id").id(),
                    url: text("url"),
                },
            ),
            "view_cancel_authentication_request" => {
                let id = value.get("request_id").id();
                self.withdraw(
                    t,
                    |ask| matches!(ask, Ask::Login { request, .. } if *request == id),
                );
            }
            "view_request_color_picker" => {
                let color = value.get("current_color").id() & 0xff_ffff;
                self.wonder(t, Ask::Color(format!("#{color:06x}")));
            }
            "view_request_date_picker" => self.wonder(
                t,
                Ask::Date {
                    kind: text("input_type"),
                    value: text("value"),
                },
            ),
            "view_web_content_crashed" => {
                tab.asks.clear();
                tab.is_loading = false;
                self.wonder(t, Ask::Crashed);
            }
            "view_request_file_picker" => self.pick_files(t, value),
            "view_request_select_dropdown" => self.pick(t, value),
            "view_close_select_dropdown" => {
                if tab.picking.take().is_some() {
                    self.page(|page| page.remove("popup", &format!("pick-{t}")));
                }
            }
            "view_request_context_menu" => self.context(t, value.get("request")),
            "view_open_new_view" => {
                let hints = value.get("hints");
                let new = match hints.get("popup").flag() {
                    true => {
                        let side = |name: &str, least: f64| {
                            Some(hints.get(name).number())
                                .filter(|s| *s > 0.0)
                                .map(|s| s.clamp(least, 4000.0))
                        };
                        let n = self.open_window(is_private);
                        if let (Some(width), Some(height)) =
                            (side("width", 380.0), side("height", 200.0))
                        {
                            let size = [
                                val("width", format!("{width:.0}")),
                                val("height", format!("{:.0}", height + draw::BAR)),
                            ];
                            self.page(|page| page.patch("app-window", &format!("w-{n}"), &size));
                        }
                        self.open_tab(n, true)
                    }
                    false => self.beside(
                        Some(value.get("view_id").id()),
                        is_private,
                        value.get("activate_tab").is("Yes"),
                    ),
                };
                self.adopt(
                    new,
                    value.get("new_view_id").id(),
                    Some(value.get("new_view_state")),
                );
                self.draw_tab(new);
                self.focus_page(new, "");
            }
            "view_activate_tab" => self.choose(n, t),
            "view_activate_tab_and_window" => self.show(t),
            "view_close" | "view_discard" => self.drop_tab(t),
            "view_restore_window" => {
                self.page(|page| page.message("activate", &format!("w-{n}"), &[]))
            }
            "view_maximize_window" => {
                self.page(|page| page.message("maximize", &format!("w-{n}"), &[]))
            }
            "view_minimize_window" => {
                self.page(|page| page.message("minimize", &format!("w-{n}"), &[]))
            }
            "view_fullscreen_window" => {
                self.page(|page| page.message("fullscreen", &format!("w-{n}"), &[]))
            }
            "view_exit_fullscreen_window" => {
                self.page(|page| page.message("unfullscreen", &format!("w-{n}"), &[]))
            }
            "view_show_validation_message" => {
                tab.hint = text("message");
                self.draw(n);
            }
            "view_screen_wake_lock_state_changed" => {
                let is_awake = value.get("state").text() != "Released";
                let prop = if is_awake {
                    flag("keep-awake")
                } else {
                    Prop::remove("keep-awake")
                };
                self.page(|page| page.patch("view", &format!("page-{t}"), &[prop]));
            }
            _ => self.refuse(value.get("view_id").id(), name, value),
        }
    }

    fn withdraw(&mut self, t: u64, is_it: impl Fn(&Ask) -> bool) {
        if let Some(tab) = self.tabs.get_mut(&t) {
            tab.asks.retain(|ask| !is_it(ask));
        }
        self.draw_tab(t);
    }

    fn show_frame(&mut self, t: u64, damage: &Value) {
        let Some(tab) = self.tabs.get_mut(&t) else {
            return;
        };
        // The first one is new for the compositor, whatever has changed.
        let damage = tab.has_picture.then_some(damage);
        let Some(props) = tab.frames.show(damage) else {
            return;
        };
        let is_new = !std::mem::replace(&mut tab.has_picture, true);
        let (size, ratio) = (tab.frames.size, tab.frames.ratio);
        let is_other = tab.shown.replace((size, ratio)) != Some((size, ratio));
        let id = format!("pixels-{t}");
        let picture = [
            val(
                "class",
                "absolute left-0 top-0 rounded-b-concentric pointer-events-none",
            ),
            val("width", format!("{:.2}", f64::from(size.0) / ratio)),
            val("height", format!("{:.2}", f64::from(size.1) / ratio)),
            val("background-image", format!("$buf({id})")),
            val(
                "background-image-source",
                format!("0 0 {} {}", size.0, size.1),
            ),
        ];
        self.page(|page| match is_new {
            true => {
                let props: Vec<Prop> = props
                    .into_iter()
                    .filter(|p| !matches!(p, Prop::Remove { .. }))
                    .collect();
                page.put("buffer", &id, &props);
                page.patch_with("view", &format!("page-{t}"), |page| {
                    page.put("view", &format!("picture-{t}"), &picture)
                });
            }
            false => {
                page.patch("buffer", &id, &props);
                if is_other {
                    page.patch("view", &format!("picture-{t}"), &picture);
                }
            }
        });
    }

    fn set_cursor(&mut self, t: u64, cursor: &Value) {
        let Some(tab) = self.tabs.get_mut(&t) else {
            return;
        };
        let own = match cursor {
            Value::Variant(1, image) => {
                frames::cursor(image.get("bitmap")).map(|c| (c, image.get("hotspot").clone()))
            }
            _ => None,
        };
        let had = tab.cursor.is_some();
        let id = format!("pointer-{t}");
        let place = format!("page-{t}");
        match own {
            Some(((props, file), hotspot)) => {
                tab.cursor = Some(file);
                let at = format!(
                    "$buf({id}) {} {}",
                    hotspot.get("x").number(),
                    hotspot.get("y").number()
                );
                self.page(|page| {
                    page.put("buffer", &id, &props);
                    page.patch("view", &place, &[val("cursor", at)]);
                });
            }
            None => {
                tab.cursor = None;
                let name = keys::cursor(&cursor.text());
                self.page(|page| {
                    page.patch("view", &place, &[val("cursor", name)]);
                    if had {
                        page.remove("buffer", &id);
                    }
                });
            }
        }
    }

    /// An empty view, for what has to be next to something in the page
    fn put_spot(&self, t: u64, x: f64, y: f64, width: f64, height: f64) {
        let props = [
            val("class", "absolute pointer-events-none"),
            val("left", format!("{x:.1}")),
            val("top", format!("{y:.1}")),
            val("width", format!("{:.1}", width.max(1.0))),
            val("height", format!("{:.1}", height.max(1.0))),
        ];
        self.page(|page| {
            page.patch_with("view", &format!("page-{t}"), |page| {
                page.put("view", &format!("spot-{t}"), &props)
            })
        });
    }

    fn ratio(&self, t: u64) -> f64 {
        self.tabs
            .get(&t)
            .and_then(|tab| self.at(tab.window))
            .map_or(1.0, |w| w.ratio)
    }

    fn put_spot_at_caret(&self, t: u64) {
        let ratio = self.ratio(t);
        let ime = self.tabs.get(&t).and_then(|tab| tab.ime.as_ref());
        let caret = ime.map_or(&Value::Empty, |ime| ime.get("caret_rect"));
        let [x, y, width, height] =
            ["x", "y", "width", "height"].map(|name| caret.get(name).number() / ratio);
        self.put_spot(t, x, y, width, height);
    }

    /// The menu of a `select`
    fn pick(&mut self, t: u64, value: &Value) {
        let ratio = self.ratio(t);
        let rect = value.get("select_rect");
        let [x, y, width, height] =
            ["x", "y", "width", "height"].map(|name| rect.get(name).number() / ratio);
        self.put_spot(t, x, y, width, height);
        let Some(tab) = self.tabs.get_mut(&t) else {
            return;
        };
        let old = tab.picking.replace(value.get("request_id").id());
        let at = [val("at", format!("spot-{t}")), flag("match-width")];
        let is_empty = value.get("items").list().is_empty();
        if is_empty {
            return self.picked(t, None);
        }
        self.page(|page| {
            if old.is_some() {
                page.remove("popup", &format!("pick-{t}"));
            }
            page.put_with("popup", &format!("pick-{t}"), &at, |page| {
                draw::options(t, value.get("items").list(), page)
            });
        });
    }

    fn picked(&mut self, t: u64, id: Option<u32>) {
        let Some(request) = self.tabs.get_mut(&t).and_then(|tab| tab.picking.take()) else {
            return;
        };
        self.view(
            t,
            "view_select_dropdown_closed",
            record! { request_id: request, selected_item_id: id },
        );
        self.page(|page| page.remove("popup", &format!("pick-{t}")));
    }

    fn pick_files(&mut self, t: u64, value: &Value) {
        if self.picking.is_some() {
            return self.view(t, "view_file_picker_closed", record! {});
        }
        self.picking = Some(t);
        let mut props = vec![
            val("mode", "open"),
            val("parent", format!("w-{}", self.tabs[&t].window)),
        ];
        if value.get("allow_multiple_files").is("Yes") {
            props.push(flag("multiple"));
        }
        let patterns: Vec<String> = value
            .get("accepted_file_types")
            .get("filters")
            .list()
            .iter()
            .flat_map(patterns)
            .collect();
        if !patterns.is_empty() {
            props.push(val(
                "filters",
                format!("What it takes:{};All:*", patterns.join(" ")),
            ));
        }
        self.page(|page| page.put("file-dialog", "pick", &props));
    }

    fn picked_files(&mut self, paths: &str) {
        self.page(|page| page.remove("file-dialog", "pick"));
        let Some(t) = self.picking.take() else {
            return;
        };
        let files = paths.lines().filter_map(|path| {
            let file = std::fs::File::open(path).ok()?;
            let modified = file.metadata().ok().and_then(|m| m.modified().ok());
            let modified = modified
                .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64);
            let name = Path::new(path).file_name()?.to_string_lossy().into_owned();
            let file = Value::Variant(0, Box::new(Value::File(Arc::new(OwnedFd::from(file)))));
            Some(record! { name: name, file_or_contents: file, last_modified: modified })
        });
        let files: Vec<Value> = files.collect();
        self.view(
            t,
            "view_file_picker_closed",
            record! { selected_files: files },
        );
    }

    fn context(&mut self, t: u64, request: &Value) {
        self.release_navigations(t);
        let ratio = self.ratio(t);
        let [x, y] =
            ["x", "y"].map(|name| request.get("widget_position").get(name).number() / ratio);
        self.put_spot(t, x, y, 1.0, 1.0);
        let Some(tab) = self.tabs.get_mut(&t) else {
            return;
        };
        tab.about = Some(request.clone());
        let at = [val("at", format!("spot-{t}"))];
        self.page(|page| {
            page.put_with("popup", &format!("context-{t}"), &at, |page| {
                draw::context(self, t, request, page)
            })
        });
    }

    /// The engine keeps what it needs for the links in a menu until they are used, or not.
    fn release_navigations(&mut self, t: u64) {
        let Some(about) = self.tabs.get_mut(&t).and_then(|tab| tab.about.take()) else {
            return;
        };
        for name in ["link_navigation", "navigation"] {
            let navigation = about.get(name);
            if navigation.exists() {
                self.tell(
                    "release_held_source_of_navigation",
                    record! { navigation_id: navigation.get("navigation_id").text() },
                );
            }
        }
    }

    /// Something from the menu of the right button
    fn act_about(&mut self, t: u64, name: &str, seat: &str) -> bool {
        let Some(about) = self.tabs.get(&t).and_then(|tab| tab.about.clone()) else {
            return false;
        };
        let (link, thing) = (about.get("link_navigation"), about.get("navigation"));
        let new = |navigation: &Value| record! { navigation: navigation.inner().clone(), activate_tab: "No" };
        let media = |action: &str| record! { action: action };
        match name {
            "link-tab" => self.view(t, "view_open_navigation_in_new_tab", new(link)),
            "link-window" => self.view(
                t,
                "view_open_navigation_in_new_window",
                record! { navigation: link.inner().clone(), is_private: "No" },
            ),
            "link-private" => {
                // It isn't told where it is from.
                let n = self.open_window(true);
                self.open(n, Some(&link.get("url").text()), seat);
            }
            "link-copy" | "thing-copy" => {
                let url = if name == "link-copy" { link } else { thing }
                    .get("url")
                    .text();
                self.copy(
                    vec![("text/plain;charset=utf-8".into(), url.into_bytes())],
                    false,
                    seat,
                );
            }
            "link-save" => self.view(
                t,
                "view_download_url",
                record! { url: link.get("url").text(), prompt_for_path: true },
            ),
            "thing-tab" => self.view(t, "view_open_navigation_in_new_tab", new(thing)),
            "thing-save" => {
                let kind = about
                    .get("image_mime_type")
                    .exists()
                    .then(|| about.get("image_mime_type").text());
                self.view(t, "view_download_url", record! { url: thing.get("url").text(), prompt_for_path: true, image_mime_type: kind });
            }
            "image-copy" => self.view(t, "view_copy_context_menu_image", record! {}),
            "media-play" => self.view(t, "view_do_context_menu_media_action", media("TogglePlay")),
            "media-mute" => self.view(t, "view_do_context_menu_media_action", media("ToggleMute")),
            "media-controls" => self.view(
                t,
                "view_do_context_menu_media_action",
                media("ToggleControls"),
            ),
            "media-loop" => self.view(t, "view_do_context_menu_media_action", media("ToggleLoop")),
            "media-full" => self.view(
                t,
                "view_do_context_menu_media_action",
                media("ToggleFullscreen"),
            ),
            "search" => {
                let url = address::search(&self.search, &about.get("selected_text").text());
                self.open(self.tabs[&t].window, Some(&url), seat);
            }
            _ => return self.act_on(t, name, seat),
        }
        true
    }

    fn notify(&mut self, value: &Value) {
        let id = value.get("id").id();
        if value.get("replaces").exists() {
            let old = value.get("replaces").id();
            if self.notes.remove(&old).is_some() {
                self.page(|page| page.remove("notification", &format!("note-{old}")));
            }
        }
        let data = value.get("data");
        let mut props = vec![
            val(
                "app",
                format!("Browser · {}", value.get("attribution").text()),
            ),
            val("app-id", APP),
            val(
                "summary",
                byo_kit::out::clean(&data.get("title").text(), 200),
            ),
            val("body", byo_kit::out::clean(&data.get("body").text(), 1000)),
            flag("default"),
        ];
        if data.get("require_interaction").flag() {
            props.push(val("timeout", "0"));
        }
        self.notes.insert(id, value.get("page_id").id());
        self.page(|page| page.put("notification", &format!("note-{id}"), &props));
        self.tell("notification_shown", record! { id: id });
    }

    fn media(&mut self, state: &Value) {
        let old = self.player.take();
        if !state.exists() {
            self.page(|page| page.remove("media-player", "player"));
        } else {
            let status = match state.get("playback_state").text().as_str() {
                "playing" => "playing",
                "paused" => "paused",
                _ => "stopped",
            };
            let can = state
                .get("supported_actions")
                .list()
                .iter()
                .filter_map(|a| match a.text().as_str() {
                    "play" => Some("play"),
                    "pause" => Some("pause"),
                    "nexttrack" => Some("next"),
                    "previoustrack" => Some("previous"),
                    "seekto" => Some("seek"),
                    _ => None,
                });
            let can: Vec<&str> = can.chain(["raise"]).collect();
            let mut props = vec![
                val("app", "Browser"),
                val("app-id", APP),
                val("status", status),
                val("can", can.join(" ")),
            ];
            for name in ["title", "artist", "album"] {
                let text = state.get(name).text();
                props.extend((!text.is_empty()).then(|| val(name, text)));
            }
            let position = state.get("position");
            if position.exists() {
                let ms = |name: &str| format!("{:.0}", position.get(name).number() * 1000.0);
                props.extend([
                    val("duration", ms("duration")),
                    val("position", ms("position")),
                ]);
                props.push(val(
                    "rate",
                    position.get("playback_rate").number().to_string(),
                ));
            }
            self.player = frames::picture(state.get("artwork")).map(|p| self.out.lock().upload(&p));
            props.extend(self.player.as_ref().map(|image| image.prop("image")));
            self.page(|page| page.put("media-player", "player", &props));
        }
        if let Some(old) = old {
            self.out.lock().forget(old);
        }
    }

    // Downloads

    fn download(&mut self, state: &Value) {
        let id = state.get("id").id();
        let path = PathBuf::from(state.get("destination").text());
        let status = state.get("status").text();
        let new = || Download {
            url: state.get("url").text(),
            path: path.clone(),
            since: Instant::now(),
            is_shown: false,
            status: String::new(),
        };
        let download = self.downloads.entry(id).or_insert_with(new);
        download.path = path;
        let is_other = download.status != status;
        download.status.clone_from(&status);
        // Those that are over at once aren't worth showing.
        let is_long = download.since.elapsed() > Duration::from_millis(700)
            || status == "Paused"
            || status == "Failed";
        let is_new = !download.is_shown && is_long;
        download.is_shown |= is_long && status != "Completed";
        let name = download
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let site = address::site(&download.url).to_owned();
        let (task, path) = (format!("load-{id}"), download.path.clone());
        match status.as_str() {
            "Completed" => {
                let was_shown = download.is_shown;
                self.page(|page| {
                    if was_shown {
                        page.remove("task", &task);
                    }
                    let props = [
                        val("app", "Browser"),
                        val("app-id", APP),
                        val("summary", name),
                        val("body", format!("Downloaded from {site}")),
                        flag("default"),
                    ];
                    page.put_with("notification", &format!("done-{id}"), &props, |page| {
                        page.put("action", &format!("view-{id}"), &[val("label", "Open")]);
                        page.put(
                            "action",
                            &format!("where-{id}"),
                            &[val("label", "Show in folder")],
                        );
                    });
                });
                tracing::info!("downloaded {}", path.display());
            }
            "Canceled" => {
                self.tell("remove_inactive_download", record! { id: id });
                self.forget_download(id);
            }
            _ if download.is_shown => {
                let is_failed = status == "Failed";
                let note = match is_failed {
                    true => state.get("error").text(),
                    false => format!("From {site}"),
                };
                let mut props = vec![
                    val("title", name),
                    val("status", note),
                    val("app-id", APP),
                    val("icon", "sf:arrow.down.circle fd:folder-download"),
                    val("unit", "bytes"),
                    val("done", state.get("downloaded_size").id().to_string()),
                    val(
                        "state",
                        if is_failed {
                            "failed"
                        } else if status == "Paused" {
                            "paused"
                        } else {
                            "running"
                        },
                    ),
                ];
                if state.get("total_size").exists() {
                    props.push(val("total", state.get("total_size").id().to_string()));
                }
                if !is_failed {
                    props.push(val(
                        "can",
                        if state.get("can_resume").flag() {
                            "pause cancel"
                        } else {
                            "cancel"
                        },
                    ));
                }
                self.page(|page| match is_new || is_other {
                    true => page.put("task", &task, &props),
                    false => page.patch("task", &task, &props),
                });
            }
            _ => {}
        }
    }

    fn forget_download(&mut self, id: u64) {
        let Some(old) = self.downloads.remove(&id) else {
            return;
        };
        self.page(|page| {
            if old.is_shown && old.status != "Completed" {
                page.remove("task", &format!("load-{id}"));
            }
            if old.status == "Completed" {
                page.remove("notification", &format!("done-{id}"));
            }
        });
    }

    fn download_event(&mut self, id: u64, kind: &str, name: &str) {
        let Some(path) = self.downloads.get(&id).map(|d| d.path.clone()) else {
            return;
        };
        match (name, kind) {
            ("load", "pause") => self.tell("pause_download", record! { id: id }),
            ("load", "resume") => self.tell("resume_download", record! { id: id }),
            ("load", "cancel") => self.tell("cancel_download", record! { id: id }),
            ("load", "close") => self.tell("remove_inactive_download", record! { id: id }),
            ("done" | "view", "activate") => {
                self.open_outside(&[val("paths", path.to_string_lossy())], None)
            }
            ("where", "activate") => self.show_folder(path.parent().unwrap_or(&path)),
            _ => {}
        }
        // What is done needs no memory any more.
        if name != "load" {
            self.tell("remove_inactive_download", record! { id: id });
            self.forget_download(id);
        }
    }

    // What the desktop says

    fn shortcut(&mut self, n: u64, props: &[Prop], seat: &str) -> bool {
        let digit = get(props, "key")
            .and_then(|k| k.parse::<usize>().ok())
            .filter(|d| (1..=9).contains(d));
        let has_command = has(props, "mod-meta") || has(props, "mod-ctrl");
        if let Some(digit) =
            digit.filter(|_| has_command && !has(props, "mod-shift") && !has(props, "mod-alt"))
        {
            let tabs = self.at(n).map(|w| w.tabs.clone()).unwrap_or_default();
            // The last one is 9, however many there are.
            let t = if digit == 9 {
                tabs.last()
            } else {
                tabs.get(digit - 1)
            };
            if let Some(&t) = t {
                self.choose(n, t);
                self.focus_page(t, seat);
            }
            return true;
        }
        let more = [
            ("next-tab", "Ctrl+Tab"),
            ("previous-tab", "Ctrl+Shift+Tab"),
            ("full", "F11"),
            ("reload", "F5"),
            ("reload-all", "Ctrl+F5"),
            ("back", "BrowserBack"),
            ("forward", "BrowserForward"),
        ];
        let items = draw::MENUS
            .iter()
            .flat_map(|(_, items)| items.iter())
            .map(|(name, _, keys)| (*name, *keys));
        let found = items
            .chain(more)
            .find(|(_, keys)| !keys.is_empty() && is_shortcut(keys, props));
        // On a Mac, ⌘[ is back.
        let mac = match get(props, "code") {
            Some("BracketLeft") if has(props, "mod-meta") => Some(if has(props, "mod-shift") {
                "previous-tab"
            } else {
                "back"
            }),
            Some("BracketRight") if has(props, "mod-meta") => Some(if has(props, "mod-shift") {
                "next-tab"
            } else {
                "forward"
            }),
            _ => None,
        };
        match mac.or(found.map(|(name, _)| name)) {
            Some(name) => self.act(n, name, seat),
            None if get(props, "key") == Some("Escape") => self.escape(n, seat),
            None => false,
        }
    }

    fn escape(&mut self, n: u64, seat: &str) -> bool {
        let Some(window) = self.at(n) else {
            return false;
        };
        if window.is_addressing {
            self.leave_address(n);
            if let Some(t) = self.front(n) {
                self.focus_page(t, seat);
            }
        } else if window.finding.is_some() {
            return self.act(n, "find-end", seat);
        } else if let Some(t) = self.front(n).filter(|t| self.tabs[t].is_loading) {
            self.view(t, "view_stop_loading", record! {});
        } else {
            return false;
        }
        true
    }

    /// A key while a page has the focus
    fn key(&mut self, t: u64, kind: &str, props: &[Prop]) -> bool {
        let Some(tab) = self.tabs.get(&t) else {
            return false;
        };
        let n = tab.window;
        let seat = get(props, "seat").unwrap_or_default().to_owned();
        let is_down = kind == "keydown";
        // Pages can't keep someone from leaving them.
        let first = [
            "Ctrl+T",
            "Ctrl+N",
            "Ctrl+Shift+N",
            "Ctrl+W",
            "Ctrl+Shift+W",
            "Ctrl+Shift+T",
            "Ctrl+Tab",
            "Ctrl+Shift+Tab",
        ];
        let is_digit = get(props, "key")
            .is_some_and(|k| k.len() == 1 && k.chars().all(|c| c.is_ascii_digit() && c != '0'));
        let is_ours = first.iter().any(|keys| is_shortcut(keys, props))
            || is_digit && (has(props, "mod-meta") || has(props, "mod-ctrl"));
        if is_down && (is_ours || tab.view.is_none() || !tab.asks.is_empty()) {
            return self.shortcut(n, props, &seat);
        }
        if self.at(n).is_some_and(|w| w.is_full) && is_down && get(props, "key") == Some("Escape") {
            self.view(t, "view_exit_fullscreen", record! {});
        }
        let code = get(props, "code").unwrap_or_default().to_owned();
        let other = (self.keys == KeyStyle::Mac && is_down)
            .then(|| mac_keys::translate(props, false))
            .flatten()
            .map(|o| o.props());
        let sent = match is_down {
            true => {
                let sent = other.unwrap_or_else(|| props.to_vec());
                self.replaced.insert(code, sent.clone());
                sent
            }
            // It is the same one that was pressed.
            false => self
                .replaced
                .remove(&code)
                .unwrap_or_else(|| props.to_vec()),
        };
        let id = self.id();
        if is_down {
            self.pressed.insert(id, (t, props.to_vec()));
        }
        self.view(
            t,
            "view_enqueue_key_event",
            record! { input_id: id, event: keys::key(is_down, &sent) },
        );
        true
    }

    /// Returns the answer to an event of a page.
    fn page_event(&mut self, t: u64, kind: &str, props: &[Prop]) -> Vec<Prop> {
        let handled = |is: bool| vec![val("handled", is.to_string())];
        let ratio = self.ratio(t);
        let Some(tab) = self.tabs.get_mut(&t) else {
            return handled(false);
        };
        let n = tab.window;
        let seat = get(props, "seat").unwrap_or_default().to_owned();
        let mouse = match kind {
            "pointerdown" => "MouseDown",
            "pointerup" => "MouseUp",
            "pointermove" => "MouseMove",
            "pointerleave" => "MouseLeave",
            "keydown" | "keyup" => return handled(self.key(t, kind, props)),
            "scroll" => {
                let id = self.id();
                self.view(
                    t,
                    "view_enqueue_mouse_event",
                    record! { input_id: id, event: keys::wheel(props, ratio) },
                );
                return handled(true);
            }
            "focus" => {
                if let Some(window) = self.window(n)
                    && std::mem::replace(&mut window.is_addressing, false)
                {
                    self.leave_address(n);
                }
                self.view(
                    t,
                    "view_set_has_system_focus",
                    record! { has_system_focus: true },
                );
                self.tell(
                    "active_view_changed",
                    record! { view_id: self.tabs[&t].view },
                );
                return handled(true);
            }
            "blur" => {
                self.replaced.clear();
                self.view(
                    t,
                    "view_set_has_system_focus",
                    record! { has_system_focus: false },
                );
                return handled(true);
            }
            "textinput" => {
                let count = |name| number(props, name).unwrap_or(0.0) as i32;
                self.type_text(
                    t,
                    get(props, "text").unwrap_or_default(),
                    count("delete-before"),
                    count("delete-after"),
                );
                return handled(true);
            }
            "composition" => {
                self.put_spot_at_caret(t);
                self.view(
                    t,
                    "view_set_marked_text_from_input_method",
                    record! { text: get(props, "text").unwrap_or_default() },
                );
                return handled(true);
            }
            _ => return handled(false),
        };
        let clicks = match kind {
            "pointerdown" => tab.count(props, Instant::now()),
            "pointerup" => tab.press.map_or(1, |(.., count)| count),
            _ => 0,
        };
        if kind == "pointerdown" {
            let is_addressing = self.at(n).is_some_and(|w| w.is_addressing);
            if is_addressing {
                self.leave_address(n);
            }
            self.page(|page| page.focus(&format!("page-{t}"), &seat));
            match number(props, "button").map(|b| b as i32) {
                Some(3) => return handled(self.act(n, "back", &seat)),
                Some(4) => return handled(self.act(n, "forward", &seat)),
                _ => {}
            }
        }
        let id = self.id();
        self.view(
            t,
            "view_enqueue_mouse_event",
            record! { input_id: id, event: keys::pointer(mouse, props, ratio, clicks) },
        );
        let mut answer = handled(true);
        if kind == "pointerdown" {
            // So that a selection can go on outside.
            answer.push(flag("capture"));
        }
        answer
    }

    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> Vec<Prop> {
        let handled = |is: bool| vec![val("handled", is.to_string())];
        let seat = get(props, "seat").unwrap_or_default().to_owned();
        let seat = seat.as_str();
        let value = get(props, "value").unwrap_or_default();
        match (id, kind) {
            ("main", _) => return handled(self.app_event(kind, props, seat)),
            ("player", _) => {
                let action = match kind {
                    "play" | "pause" | "stop" => kind,
                    "play-pause" => "play",
                    "next" => "nexttrack",
                    "previous" => "previoustrack",
                    "seek" => "seekto",
                    "activate" => {
                        let loud = self
                            .tabs
                            .iter()
                            .find(|(_, tab)| tab.is_loud)
                            .map(|(t, _)| *t);
                        if let Some(t) = loud {
                            self.show(t);
                        }
                        return handled(loud.is_some());
                    }
                    _ => return handled(false),
                };
                let to = number(props, "position").map(|p| p / 1000.0);
                self.tell(
                    "media_session_action",
                    record! { action: action, seek_time: to },
                );
                return handled(true);
            }
            ("trouble", _) => {
                self.page(|page| page.remove("notification", "trouble"));
                return handled(true);
            }
            ("pick", "select" | "close") => {
                self.picked_files(get(props, "paths").unwrap_or_default());
                return handled(true);
            }
            ("search" | "suggest" | "popups" | "scripts", "change") => {
                match id {
                    "search" => value.clone_into(&mut self.search),
                    "suggest" => self.suggests = value == "true",
                    "popups" => self.blocks_popups = value != "false",
                    _ => self.has_scripts = value != "false",
                }
                self.apply();
                self.draw_all();
                return handled(true);
            }
            _ => {}
        }
        let Some((name, n)) = split(id) else {
            return handled(false);
        };
        let is_known = match (name, kind) {
            ("page", _) => return self.page_event(n, kind, props),
            ("w", _) => self.window_event(n, kind, props, seat),
            ("body", "keydown") => self.body_key(n, props, seat),
            ("pages", "resize") => {
                let side = |name| number(props, name).unwrap_or(0.0);
                let (space, ratio) = ((side("width"), side("height")), side("scale").max(0.1));
                let Some(window) = self.window(n).filter(|_| space.0 >= 1.0 && space.1 >= 1.0)
                else {
                    return handled(true);
                };
                (window.space, window.ratio) = (space, ratio);
                window.tabs.clone().into_iter().for_each(|t| self.fit(t));
                self.draw(n);
                true
            }
            ("address-box", "pointerup") => {
                // The first click is for all of it.
                if self.at(n).is_some_and(|w| !w.is_addressing) {
                    self.focus_address(n, seat);
                }
                false
            }
            ("address", "input") => {
                if let Some(window) = self.window(n) {
                    window.typed = Some(value.to_owned());
                    window.is_addressing = true;
                }
                self.guess(n);
                true
            }
            ("address", "change") => {
                if has(props, "entered") {
                    let at = self.at(n).map_or(0, |w| w.guess);
                    if self.at(n).is_some_and(|w| w.guesses.is_empty()) && !value.trim().is_empty()
                    {
                        let url = address::meant(value)
                            .unwrap_or_else(|| address::search(&self.search, value));
                        if let Some(t) = self.front(n) {
                            self.go(t, &url);
                            self.focus_page(t, seat);
                        }
                    } else {
                        self.take(n, at, seat);
                    }
                } else if self.at(n).is_some_and(|w| w.typed.is_none()) {
                    // Someone who presses a suggestion has left the field, too.
                    if let Some(window) = self.window(n) {
                        window.is_addressing = false;
                    }
                }
                true
            }
            ("find", "input") => {
                if let Some(window) = self.window(n) {
                    window.finding = Some(value.to_owned());
                }
                if let Some(t) = self.front(n) {
                    let case = if value.chars().any(char::is_uppercase) {
                        "CaseSensitive"
                    } else {
                        "CaseInsensitive"
                    };
                    self.view(
                        t,
                        "view_find_in_page",
                        record! { query: value, case_sensitivity: case },
                    );
                }
                true
            }
            ("find", "change") if has(props, "entered") => self.act(n, "find-next", seat),
            ("sought", "input") => {
                if let Some(window) = self.window(n) {
                    value.clone_into(&mut window.sought);
                }
                self.draw(n);
                true
            }
            ("past", "range") => {
                let side = |name| number(props, name).unwrap_or(0.0) as usize;
                if let Some(window) = self.window(n) {
                    window.range = (side("first"), side("last") + 1);
                }
                self.draw(n);
                true
            }
            ("past", "open") => {
                let at = number(props, "index").unwrap_or(0.0) as usize;
                let url = self.past(n).get(at).map(|p| p.url.clone());
                if let (Some(url), Some(t)) = (url, self.front(n)) {
                    self.go(t, &url);
                    self.focus_page(t, seat);
                }
                true
            }
            ("tab", "pointerdown") => {
                // The middle button closes it.
                if number(props, "button") == Some(1.0) {
                    self.close_tab(n);
                } else if let Some(window) = self.tabs.get(&n).map(|tab| tab.window) {
                    self.choose(window, n);
                    self.focus_page(n, seat);
                }
                true
            }
            ("shut", "pointerdown") => {
                self.close_tab(n);
                true
            }
            ("sound", "pointerdown") => self.act_on(n, "mute", seat),
            ("card", "keydown") => {
                let button = self
                    .tabs
                    .get(&n)
                    .and_then(|tab| tab.asks.front())
                    .map(Ask::buttons)
                    .unwrap_or_default();
                let chosen = match get(props, "key") {
                    Some("Enter") => button.last(),
                    Some("Escape") => button.first(),
                    _ => None,
                };
                if let Some((name, ..)) = chosen {
                    self.decide(n, name, seat);
                }
                chosen.is_some()
            }
            ("file", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", id));
                for path in get(props, "paths").unwrap_or_default().lines() {
                    self.open(n, Some(&address::of_file(path)), seat);
                }
                true
            }
            ("save", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", id));
                let path = get(props, "paths")
                    .and_then(|p| p.lines().next())
                    .map(|p| p.as_bytes().to_vec());
                if let Some(request) = self.saving.remove(&n) {
                    self.tell(
                        "answer_download_path",
                        record! { request_id: request, path: path },
                    );
                }
                true
            }
            ("pick", "close") => {
                self.picked(n, None);
                true
            }
            ("context" | "entries", "close") => {
                self.page(|page| page.remove("popup", id));
                if name == "context" {
                    self.release_navigations(n);
                }
                true
            }
            ("note", "activate" | "close") => {
                let message = if kind == "activate" {
                    "notification_clicked"
                } else {
                    "notification_closed"
                };
                let by_user = get(props, "reason") == Some("dismissed");
                let values = if kind == "activate" {
                    record! { id: n }
                } else {
                    record! { id: n, by_user: by_user }
                };
                self.tell(message, values);
                self.notes.remove(&n);
                self.page(|page| page.remove("notification", id));
                true
            }
            ("load" | "done" | "view" | "where", _) => {
                self.download_event(n, kind, name);
                true
            }
            _ => return handled(self.press(name, n, kind, value, seat)),
        };
        handled(is_known)
    }

    /// Buttons and menus, which have what they do in their names
    fn press(&mut self, name: &str, n: u64, kind: &str, value: &str, seat: &str) -> bool {
        let Some((what, rest)) = name.split_once('-') else {
            return false;
        };
        let at = || rest.parse::<usize>().unwrap_or(usize::MAX);
        match (what, kind) {
            ("do", "press") | ("menu", "activate") => self.act(n, rest, seat),
            ("ctx", "activate") => {
                let is_known = self.act_about(n, rest, seat);
                if is_known && let Some(tab) = self.tabs.get_mut(&n) {
                    // What it has used isn't ours to give back.
                    tab.about = tab
                        .about
                        .take()
                        .filter(|_| !rest.ends_with("-tab") && rest != "link-window");
                }
                is_known
            }
            ("option", "activate") => {
                self.picked(n, rest.parse().ok());
                true
            }
            ("entry", "activate") => {
                self.use_entry(n, at());
                true
            }
            ("say", "press") => {
                self.decide(n, rest, seat);
                true
            }
            ("field", "input" | "change") => {
                if let Some(tab) = self.tabs.get_mut(&n) {
                    tab.typed.insert(at(), value.to_owned());
                }
                true
            }
            ("guess", "pointerdown") => {
                self.take(n, at(), seat);
                true
            }
            ("mark", "pointerdown") | ("often", "pointerdown") => {
                let url = match what {
                    "mark" => self.places.marks.get(at()).map(|m| m.url.clone()),
                    _ => self
                        .places
                        .often(draw::OFTEN)
                        .get(at())
                        .map(|p| p.url.clone()),
                };
                if let (Some(url), Some(t)) = (url, self.front(n)) {
                    self.go(t, &url);
                    self.focus_page(t, seat);
                }
                true
            }
            _ => false,
        }
    }

    /// The history that is shown
    pub fn past(&self, n: u64) -> Vec<&Visited> {
        self.places
            .search(self.at(n).map_or("", |w| w.sought.as_str()))
    }

    fn body_key(&mut self, n: u64, props: &[Prop], seat: &str) -> bool {
        let Some(window) = self.window(n) else {
            return false;
        };
        let count = window.guesses.len();
        if window.is_addressing && count > 0 {
            match get(props, "key") {
                Some("ArrowDown") => window.guess = (window.guess + 1) % count,
                Some("ArrowUp") => window.guess = (window.guess + count - 1) % count,
                _ => return self.shortcut(n, props, seat),
            }
            self.draw(n);
            return true;
        }
        self.shortcut(n, props, seat)
    }

    fn window_event(&mut self, n: u64, kind: &str, props: &[Prop], seat: &str) -> bool {
        match kind {
            "close" => self.close_window(n),
            "activate" => {
                if let Some(at) = self.windows.iter().position(|(id, _)| *id == n) {
                    // The last one is where links of others go to.
                    let window = self.windows.remove(at);
                    self.windows.push(window);
                }
                if let Some(t) = self.front(n) {
                    self.focus_page(t, seat);
                }
            }
            "configure" => {
                let size = number(props, "width").zip(number(props, "height"));
                let is_full = get(props, "mode") == Some("fullscreen");
                let is_small = has(props, "minimized");
                let Some(window) = self.window(n) else {
                    return false;
                };
                if let Some(size) = size {
                    window.size = size;
                }
                let was_full = std::mem::replace(&mut window.is_full, is_full);
                let was_small = std::mem::replace(&mut window.is_small, is_small);
                let front = window.active;
                if let Some((width, height)) = size {
                    let size = [
                        val("width", width.to_string()),
                        val("height", height.to_string()),
                    ];
                    self.page(|page| page.patch("app-window", &format!("w-{n}"), &size));
                }
                if was_full != is_full {
                    self.view(
                        front,
                        "view_set_is_fullscreen",
                        record! { is_fullscreen: if is_full { "Yes" } else { "No" } },
                    );
                    if !is_full {
                        self.view(front, "view_exit_fullscreen", record! {});
                    }
                    self.draw(n);
                }
                if was_small != is_small {
                    self.see(front);
                }
            }
            _ => return false,
        }
        true
    }

    fn app_event(&mut self, kind: &str, props: &[Prop], seat: &str) -> bool {
        match kind {
            // Whoever asked shows the window in front, if there is one.
            "activate" if !self.windows.is_empty() => return false,
            "activate" => {
                let n = self.open_window(false);
                self.open(n, None, seat);
            }
            "action" => {
                let n = self.open_window(get(props, "name") == Some("private"));
                self.open(n, None, seat);
            }
            "open" => {
                let paths = get(props, "paths")
                    .unwrap_or_default()
                    .lines()
                    .map(address::of_file);
                let all: Vec<String> = paths.chain(get(props, "url").map(str::to_owned)).collect();
                self.open_all(&all, seat);
            }
            "quit" => {
                self.is_quitting = true;
                self.keep_before_quitting();
                match self.windows.last() {
                    Some((n, _)) => self.close_window(*n),
                    None => return true,
                }
            }
            _ => return false,
        }
        true
    }

    fn keep_before_quitting(&mut self) {
        self.is_quitting = false;
        self.keep();
        self.is_quitting = true;
    }

    /// Links from other programs. They never go to private windows.
    pub fn open_all(&mut self, urls: &[String], seat: &str) {
        for url in urls {
            let Some(url) = address::meant(url) else {
                continue;
            };
            let window = self
                .windows
                .iter()
                .rev()
                .find(|(_, w)| !w.is_private)
                .map(|(n, _)| *n);
            let n = window.unwrap_or_else(|| self.open_window(false));
            self.open(n, Some(&url), seat);
            self.page(|page| page.message("activate", &format!("w-{n}"), &[]));
        }
    }

    fn look_at(&mut self, props: &[Prop]) {
        if let Some(scheme) = get(props, "color-scheme") {
            self.look.is_dark = scheme != "light";
        }
        let color = get(props, "accent")
            .and_then(|a| u32::from_str_radix(a.trim_start_matches('#'), 16).ok());
        self.look.accent = color.unwrap_or(self.look.accent);
        self.tell(
            "ui_info_changed",
            record! { info: crate::hub::info(self.look.is_dark, &[]) },
        );
        for (t, tab) in &self.tabs {
            if tab.view.is_some() {
                self.view(
                    *t,
                    "view_set_system_theme",
                    record! { theme: theme::theme(self.look.is_dark, self.look.accent) },
                );
                self.view(*t, "view_update_interface_color_scheme", record! {});
            }
        }
    }

    /// An object of someone else
    fn observed(&mut self, kind: &str, id: &str, props: &[Prop]) {
        match kind {
            "appearance" => self.look_at(props),
            "key-bindings" => {
                if has(props, "style") {
                    self.keys = KeyStyle::from_props(props);
                }
            }
            "opener" => self.opener = Some(id.to_owned()),
            "clipboard" => {
                let own = id.rsplit(':').next().unwrap_or(id);
                if id.split(':').next() == Some(self.client.as_str())
                    && self.copies.iter().any(|c| c.id == own)
                {
                    return;
                }
                let is_primary = has(props, "primary");
                let seat = get(props, "seat").unwrap_or_default();
                if self
                    .copies
                    .iter()
                    .any(|c| c.is_primary == is_primary && c.seat == seat)
                {
                    self.uncopy(is_primary);
                }
                self.others.retain(|o| o.id != id);
                let types = get(props, "types")
                    .unwrap_or_default()
                    .split(',')
                    .map(|t| t.trim().to_owned())
                    .collect();
                self.others.push(Others {
                    id: id.to_owned(),
                    types,
                    is_primary,
                });
            }
            _ => {}
        }
    }

    pub fn command(&mut self, command: Command) {
        match command {
            Command::Message {
                kind,
                target,
                props,
                ..
            } if kind.as_str() == "release" => {
                let frame = number(&props, "frame").unwrap_or(0.0) as u64;
                let id = target.rsplit(':').next().unwrap_or_default();
                if let Some(("pixels", t)) = split(id)
                    && let Some(tab) = self.tabs.get_mut(&t)
                {
                    let back = tab.frames.released(frame);
                    self.give_back(back);
                }
            }
            Command::Response { seq, props, .. } => {
                if let Some(asked) = self.asked.remove(&seq) {
                    self.answered(asked, &props);
                }
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets
                    .first()
                    .map(|t| t.rsplit(':').next().unwrap_or_default().to_owned())
                    .unwrap_or_default();
                let answer = match (kind.as_str(), split(&target)) {
                    ("paste", _) => self.paste(&target, &props),
                    ("text-context", Some(("page", t))) => self.text_context(t),
                    _ => vec![val("error", "unhandled")],
                };
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let id = id.rsplit(':').next().unwrap_or(&id).to_owned();
                let answer = self.event(kind.as_str(), &id, &props);
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
            }
            Command::Upsert { kind, id, props } | Command::Patch { kind, id, props } => {
                self.observed(&kind, &id, &props);
            }
            Command::Destroy { kind, id } => match &*kind {
                "clipboard" => self.others.retain(|o| *o.id != *id),
                "opener" => self.opener = None,
                _ => {}
            },
            _ => {}
        }
    }

    /// What is around the caret, for input methods
    fn text_context(&self, t: u64) -> Vec<Prop> {
        let Some(tab) = self
            .tabs
            .get(&t)
            .filter(|tab| tab.takes_text() && !tab.is_secret())
        else {
            return vec![val("error", "unhandled")];
        };
        self.put_spot_at_caret(t);
        let ime = tab.ime.as_ref().unwrap_or(&Value::Empty);
        let text = |name: &str| ime.get(name).text();
        vec![
            val("before", text("text_before_cursor")),
            val("selected", ""),
            val("after", text("text_after_cursor")),
            val("caret", format!("{}:spot-{t}", self.client)),
        ]
    }
}

pub fn downloads() -> PathBuf {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    std::env::var_os("XDG_DOWNLOAD_DIR").map_or_else(|| home.join("Downloads"), PathBuf::from)
}

fn read_all(file: &OwnedFd) -> Vec<u8> {
    let mut data = Vec::new();
    let path = format!("/proc/self/fd/{}", std::os::fd::AsRawFd::as_raw_fd(file));
    if let Ok(file) = std::fs::File::open(path) {
        let _ = std::io::Read::read_to_end(&mut std::io::Read::take(file, MOST_COPIED), &mut data);
    }
    data
}

/// The data of an answer to `?paste`
fn copied(props: &[Prop]) -> Option<Vec<u8>> {
    if let Some(text) = get(props, "text") {
        return Some(text.as_bytes().to_vec());
    }
    if let Some(data) = get(props, "data") {
        return BASE64.decode(data).ok();
    }
    byo::memory::read(get(props, "path")?, MOST_COPIED).ok()
}

fn representation(kind: &str, data: Vec<u8>) -> Value {
    record! { name: kind, data: Value::Variant(0, Box::new(Value::Bytes(data))) }
}

/// The names of files that a page takes
fn patterns(filter: &Value) -> Vec<String> {
    let images = [
        "png", "jpg", "jpeg", "gif", "webp", "svg", "avif", "bmp", "heic",
    ];
    let videos = ["mp4", "webm", "mkv", "mov", "avi", "ogv"];
    let sounds = ["mp3", "m4a", "ogg", "opus", "flac", "wav"];
    let all = |ends: &[&str]| ends.iter().map(|end| format!("*.{end}")).collect();
    let text = filter.text();
    match (filter, text.as_str()) {
        (Value::Variant(0, _), "Image") | (_, "image/*") => all(&images),
        (Value::Variant(0, _), "Video") | (_, "video/*") => all(&videos),
        (Value::Variant(0, _), "Audio") | (_, "audio/*") => all(&sounds),
        (Value::Variant(1, _), "image/jpeg") => all(&["jpg", "jpeg"]),
        (Value::Variant(1, _), "text/plain") => all(&["txt"]),
        (Value::Variant(1, _), kind) => {
            // `image/svg+xml` is `svg`.
            let end = kind
                .rsplit('/')
                .next()
                .unwrap_or(kind)
                .split('+')
                .next()
                .unwrap_or(kind);
            let is_plain = end.chars().all(|c| c.is_ascii_alphanumeric()) && end.len() < 6;
            if is_plain {
                vec![format!("*.{end}")]
            } else {
                Vec::new()
            }
        }
        (_, end) => {
            let end: String = end
                .trim_start_matches('.')
                .chars()
                .filter(|c| c.is_alphanumeric())
                .collect();
            if end.is_empty() {
                Vec::new()
            } else {
                vec![format!("*.{end}")]
            }
        }
    }
}

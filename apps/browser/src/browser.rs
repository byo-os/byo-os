//! What is open, and what happens with it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use byo::{Command, Prop};
use byo_kit::component::{self, Installer};
use byo_kit::keys::{KeyStyle, is_shortcut};
use byo_kit::mac_keys;
use byo_kit::motion::{Point, Track};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_kit::settings::{Heard, Settings};
use byo_kit::share;
use byo_web_app::fetch::Found;
use byo_web_app::store::Store;
use byo_webview::url::Url;
use byo_webview::words::{Do, Here, Words};

use crate::asks::Ask;
use crate::bridge::{News, Said, What};
use crate::downloads::{Downloads, Wish};
use crate::exchange::{self, Item};
use crate::hub::Engine;
use crate::places::{Mark, Open, Places, Tabs, Visited};
use crate::swipe::{self, Begun, Feel, Next, Side, Style, Swipe};
use crate::tab::{Filling, HISTORY, Installing, Tab};
use crate::theme::Look;
use crate::wire::Value;
use crate::{address, draw, extension, frames, keys, phone, platform, record, settings, theme};

pub const APP: &str = "org.byo.Browser";
const SIZE: (f64, f64) = (1100.0, 720.0);
/// How long after a press a page can ask to be installed. Browsers have the same for other things.
const JUST_NOW: Duration = Duration::from_secs(5);
/// If a page asks for it, someone may still have clicked on that when the answers appear.
const CALM: Duration = Duration::from_millis(700);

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
    /// The address is at the bottom then, see `phone.rs`.
    pub is_phone: bool,
    /// On a phone, only the name of the website is there, as someone reads.
    pub is_compact: bool,
    /// How far a page was scrolled in the same direction
    pub scrolled: f64,
    /// The finger at an edge
    pub edge: Option<phone::Finger>,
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
    /// All tabs are shown at once.
    pub has_overview: bool,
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
    /// What the writing tools have made, with the number that [`Words`] knows
    Write(u64),
}

struct Copy {
    id: String,
    seat: String,
    /// The type and the data
    items: Vec<Item>,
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
    /// The page that it was looked up for
    page: String,
}

pub struct Browser {
    pub out: SharedOut,
    settings: Settings,
    /// What we are called, for IDs in props
    client: String,
    start: Start,
    engine: Option<Box<dyn Engine>>,
    /// Why there is none
    pub trouble: Option<String>,
    /// It isn't installed.
    pub is_missing: bool,
    pub installer: Installer,
    /// How to ask a website what it would be as an app: with a number, its address and its title
    pub examine: fn(u64, String, String),
    /// Where apps that were made from websites are
    pub store: Store,
    crashes: Vec<Instant>,
    pub places: Places,
    pub windows: Vec<(u64, Window)>,
    pub tabs: HashMap<u64, Tab>,
    next: u64,
    pub look: Look,
    /// What pages look like now
    worn: Look,
    pub keys: KeyStyle,
    pub search: String,
    pub suggests: bool,
    pub blocks_popups: bool,
    pub has_scripts: bool,
    /// Tabs are at the side, not above the pages.
    pub has_sidebar: bool,
    /// What going back with fingers looks like
    swipes: Style,
    /// Keys that a page has now, which are ours if it doesn't want them
    pressed: HashMap<u64, (u64, Vec<Prop>)>,
    /// What each key was when it was pressed
    replaced: HashMap<String, Vec<Prop>>,
    asked: HashMap<u64, Asked>,
    downloads: Downloads,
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
    /// Looking up what is in pages, reading it aloud and so on
    pub words: Words,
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
        out.batch(|em| {
            em.observe_many(&[
                "appearance",
                "theme",
                "skin",
                "key-bindings",
                "clipboard",
                "opener",
            ])?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let settings = Settings::new(settings::DOMAIN, APP, "Browser", &settings::CARDS);
        settings.start(&out);
        let words = Words::new(out.clone(), client.clone());
        Self {
            out,
            settings,
            client,
            start,
            engine: None,
            trouble: None,
            is_missing: false,
            installer: Installer::new(&crate::hub::COMPONENT, APP),
            examine: |_, _, _| (),
            store: Store::of_user(),
            crashes: Vec::new(),
            places,
            windows: Vec::new(),
            tabs: HashMap::new(),
            next: 0,
            look: Look::default(),
            worn: Look::default(),
            keys: KeyStyle::default(),
            search: "DuckDuckGo".into(),
            suggests: false,
            blocks_popups: true,
            has_scripts: true,
            has_sidebar: false,
            swipes: Style::default(),
            pressed: HashMap::new(),
            replaced: HashMap::new(),
            asked: HashMap::new(),
            downloads: Downloads::new("", "Browser", APP),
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
            words,
            now,
        }
    }

    pub fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// Whether there is still something to do. Downloads go on without windows.
    pub fn is_needed(&self) -> bool {
        !self.windows.is_empty()
            || self.settings.is_open()
            || self.picking.is_some()
            || self.downloads.are_needed()
            || self.installer.is_running()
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
                self.worn = self.look.clone();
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

    /// Nothing is closed after all.
    fn stay(&mut self) {
        self.is_quitting = false;
        for (_, window) in &mut self.windows {
            window.is_closing = false;
        }
    }

    /// The hub has ended, which shouldn't happen. Everything is loaded again, unless that is why.
    pub fn lost(&mut self) {
        self.engine = None;
        self.stay();
        self.pressed.clear();
        for t in self.tabs.keys().copied().collect::<Vec<_>>() {
            self.end_swipe(t);
        }
        self.words.forget_hub(0);
        self.tabs.keys().for_each(|t| self.words.forget(*t));
        let now = Instant::now();
        self.crashes
            .retain(|c| now.duration_since(*c) < Duration::from_secs(60));
        self.crashes.push(now);
        for tab in self.tabs.values_mut() {
            tab.view = None;
            (tab.past, tab.feel) = Default::default();
            tab.asks.clear();
            tab.is_loading = false;
            if let Some(installing) = &mut tab.installing {
                installing.port = None;
            }
        }
        if self.crashes.len() > 2 {
            self.trouble = Some("The browser engine crashed several times.".into());
        } else {
            self.start();
        }
        // What it said is over, too.
        self.media(&Value::Empty);
        let mut page = Page::new(());
        self.downloads.clear(&mut page);
        for id in std::mem::take(&mut self.notes).into_keys() {
            page.remove("notification", &format!("note-{id}"));
        }
        for t in self.tabs.keys() {
            page.patch("view", &format!("page-{t}"), &[Prop::remove("keep-awake")]);
        }
        page.send(&self.out);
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
        self.open_window_at(is_private, None)
    }

    fn open_window_at(&mut self, is_private: bool, at: Option<(f64, f64)>) -> u64 {
        let n = self.id();
        let size = self.windows.last().map_or(SIZE, |(_, w)| w.size);
        self.page(|page| draw::window(n, size, at, is_private, page));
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
        self.page(|page| draw::new_tab(n, t, page));
        let pinned = self.pinned(n);
        if let Some(window) = self.window(n) {
            let at = window
                .tabs
                .iter()
                .position(|o| *o == window.active)
                .map_or(window.tabs.len(), |i| i + 1);
            window.tabs.insert(at.max(pinned), t);
        }
        if is_front || self.front(n).is_none() {
            self.choose(n, t);
        } else {
            self.draw(n);
        }
        t
    }

    /// How many tabs of a window are pinned. They are before the others.
    fn pinned(&self, n: u64) -> usize {
        let tabs = self.at(n).map(|w| w.tabs.iter()).into_iter().flatten();
        tabs.filter(|t| self.tabs.get(t).is_some_and(|tab| tab.is_pinned))
            .count()
    }

    /// Put a tab of a window where it should be among the others, or as close as it may get.
    fn place_tab(&mut self, n: u64, t: u64, index: usize) {
        if let Some(window) = self.window(n) {
            window.tabs.retain(|o| *o != t);
        }
        let pinned = self.pinned(n);
        let is_pinned = self.tabs.get(&t).is_some_and(|tab| tab.is_pinned);
        if let Some(window) = self.window(n) {
            let at = match is_pinned {
                true => index.min(pinned),
                false => index.clamp(pinned, window.tabs.len()),
            };
            window.tabs.insert(at, t);
        }
    }

    fn pin(&mut self, t: u64, is_pinned: bool) {
        let Some(tab) = self.tabs.get_mut(&t) else {
            return;
        };
        tab.is_pinned = is_pinned;
        let n = tab.window;
        let last = self.pinned(n);
        // The last of the pinned ones, or the first of the others
        self.place_tab(n, t, last.saturating_sub(usize::from(is_pinned)));
        self.draw(n);
    }

    /// A tab goes to another window, with its page, which doesn't notice anything of it. Private
    /// ones stay among themselves.
    fn move_tab(&mut self, t: u64, to: u64, index: usize, seat: &str) {
        let Some(from) = self.tabs.get(&t).map(|tab| tab.window) else {
            return;
        };
        let (Some(old), Some(new)) = (self.at(from), self.at(to)) else {
            return;
        };
        if from == to || old.is_private != new.is_private {
            return;
        }
        let (space, ratio) = (old.space, old.ratio);
        let is_last = old.tabs.len() == 1;
        if let Some(tab) = self.tabs.get_mut(&t) {
            tab.window = to;
        }
        // It has to be somewhere else before the place where it was goes.
        let tab = &self.tabs[&t];
        self.page(|page| draw::moved_tab(to, t, tab, page));
        if let Some(window) = self.window(to)
            && window.space.0 == 0.0
        {
            (window.space, window.ratio) = (space, ratio);
        }
        self.place_tab(to, t, index);
        if is_last {
            // Some of the window has come along.
            self.page(|page| draw::forget_window(from, page));
        }
        self.leave_window(from, t, "");
        self.choose(to, t);
        self.focus_page(t, seat);
    }

    fn detach(&mut self, t: u64, at: Option<(f64, f64)>, seat: &str) {
        let window = self.tabs.get(&t).and_then(|tab| self.at(tab.window));
        // The only one has a window of its own already.
        let Some(is_private) = window.filter(|w| w.tabs.len() > 1).map(|w| w.is_private) else {
            return;
        };
        let n = self.open_window_at(is_private, at);
        self.move_tab(t, n, 0, seat);
    }

    /// A tab isn't in a window any more. The next one is shown then.
    fn leave_window(&mut self, n: u64, t: u64, seat: &str) {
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
            self.focus_page(next, seat);
        } else {
            self.draw(n);
        }
    }

    /// Something with the tabs of a window
    fn tabs_event(&mut self, n: u64, kind: &str, props: &[Prop], seat: &str) -> bool {
        match kind {
            "new" => drop(self.open(n, None, seat)),
            "attach" => {
                let tab = get(props, "tab").and_then(split);
                let index = number(props, "index").unwrap_or(0.0) as usize;
                if let Some((_, t)) = tab {
                    self.move_tab(t, n, index, seat);
                }
            }
            "overview" => {
                let is_open = has(props, "open");
                self.set_overview(n, is_open);
                if let Some(t) = self.front(n).filter(|_| !is_open) {
                    self.focus_page(t, seat);
                }
            }
            _ => return false,
        }
        true
    }

    /// Pages draw themselves as long as there are small pictures of them.
    fn set_overview(&mut self, n: u64, is_open: bool) {
        let Some(window) = self.window(n) else {
            return;
        };
        if std::mem::replace(&mut window.has_overview, is_open) != is_open {
            for t in window.tabs.clone() {
                self.see(t);
            }
        }
    }

    fn tab_event(&mut self, t: u64, kind: &str, props: &[Prop], seat: &str) -> bool {
        let Some(n) = self.tabs.get(&t).map(|tab| tab.window) else {
            return false;
        };
        match kind {
            "select" => {
                if self.front(n) != Some(t) {
                    self.choose(n, t);
                }
                self.focus_page(t, seat);
            }
            "close" => self.close_tab(t),
            "move" => {
                let index = number(props, "index").unwrap_or(0.0) as usize;
                self.place_tab(n, t, index);
                self.draw(n);
            }
            "pin" => self.pin(t, get(props, "pinned") == Some("true")),
            "mute" => return self.act_on(t, "mute", seat),
            "detach" => {
                let at = number(props, "x").zip(number(props, "y"));
                // The pointer is on the bar of the new window then.
                self.detach(t, at.map(|(x, y)| (x - 100.0, y - 20.0)), seat);
            }
            _ => return false,
        }
        true
    }

    /// Open an address, or the page for new tabs, and give the focus to what makes sense.
    pub fn open(&mut self, n: u64, url: Option<&str>, seat: &str) -> u64 {
        let t = self.open_tab(n, true);
        match url {
            Some(url) => {
                self.go(t, url);
                self.focus_page(t, seat);
            }
            // On a phone, the keyboard would cover what one can choose from.
            None if self.at(n).is_some_and(|w| w.is_phone) => {}
            None => self.focus_address(n, seat),
        }
        t
    }

    fn choose(&mut self, n: u64, t: u64) {
        let Some(window) = self.window(n) else {
            return;
        };
        let old = std::mem::replace(&mut window.active, t);
        let had_overview = window.has_overview;
        (window.typed, window.finding) = (None, None);
        window.guesses.clear();
        window.is_addressing = false;
        window.expand();
        // This one may have been measured last.
        if let Some((space, ratio)) = self.tabs.get(&t).and_then(|tab| tab.space)
            && let Some(window) = self.window(n)
        {
            (window.space, window.ratio) = (space, ratio);
        }
        if had_overview {
            let closed = [val("open", "false")];
            self.page(|page| page.message("overview", &format!("tabs-{n}"), &closed));
            self.set_overview(n, false);
        }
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
        let window = self.at(tab.window);
        let is_seen = window.is_some_and(|w| (is_front || w.has_overview) && !w.is_small);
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
        let own = self.tabs.get(&t).and_then(|tab| tab.space);
        let (space, ratio) = own.unwrap_or((window.space, window.ratio));
        let side = |side: f64| (side * ratio).round() as i32;
        let (width, height) = (side(space.0), side(space.1));
        if width > 0 && height > 0 {
            self.view(t, "view_set_viewport", record! { size: record! { width: width, height: height }, device_pixel_ratio: ratio });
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
            system_theme: theme::theme(&self.look),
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
            window.expand();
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
        self.words.close(t);
        if let Some(view) = tab.view {
            self.tell("destroy_view", record! { view_id: view });
        }
        if self.picking == Some(t) {
            self.picking = None;
            self.page(|page| page.remove("file-dialog", "pick"));
        }
        let n = tab.window;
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
        self.leave_window(n, t, "");
        // Nothing shows these any more.
        self.page(|page| {
            if tab.has_picture {
                page.remove("buffer", &format!("pixels-{t}"));
            }
            if tab.cursor.is_some() {
                page.remove("buffer", &format!("pointer-{t}"));
            }
            if let Some(swipe) = &tab.swipe {
                swipe.forget_buffer(t, page);
            }
            if tab.picking.is_some() {
                page.remove("popup", &format!("pick-{t}"));
            }
        });
        let of_app = tab.installing.and_then(|i| i.icon);
        let of_swipe = tab.swipe.and_then(|swipe| swipe.icon);
        for icon in tab.icon.into_iter().chain(of_app).chain(of_swipe) {
            self.out.lock().forget(icon);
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
        if self.windows.is_empty() {
            self.settings.close(&self.out);
        }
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
        // The pages of one that is closing go one after the other. The last window is still there the next time.
        let windows = self
            .windows
            .iter()
            .filter(|(_, w)| !w.is_private && !w.is_closing);
        let mark = |t: &u64| {
            let tab = self
                .tabs
                .get(t)
                .filter(|tab| !address::is_blank(&tab.url))?;
            Some(Open {
                url: tab.url.clone(),
                title: tab.title.clone(),
                is_pinned: tab.is_pinned,
            })
        };
        let open: Vec<Tabs> = windows
            .map(|(_, w)| w.tabs.iter().filter_map(mark).collect())
            .filter(|w: &Vec<_>| !w.is_empty())
            .collect();
        if !open.is_empty() && !self.is_quitting {
            self.places.keep_open(&open);
        }
    }

    /// From time to time. Returns when to come back.
    pub fn tick(&mut self) -> Duration {
        self.wear();
        if std::mem::take(&mut self.is_changed) {
            self.keep();
        }
        let wait = self.go_on_swiping(Instant::now());
        wait.unwrap_or(Duration::from_secs(3))
            .min(Duration::from_secs(3))
    }

    fn restore(&mut self, n: u64, seat: &str) {
        let before = std::mem::take(&mut self.places.before);
        let old = self
            .front(n)
            .filter(|t| self.tabs[t].is_ours() && address::is_blank(&self.tabs[t].url));
        for (i, tabs) in before.into_iter().enumerate() {
            let n = if i == 0 { n } else { self.open_window(false) };
            let mut first = None;
            for open in tabs {
                let t = self.id();
                let tab = Tab {
                    url: open.url,
                    title: open.title,
                    is_pinned: open.is_pinned,
                    ..Tab::new(n)
                };
                self.tabs.insert(t, tab);
                self.page(|page| draw::new_tab(n, t, page));
                self.place_tab(n, t, usize::MAX);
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

    /// How high the toolbar is, which themes can change
    pub fn bar_height(&self) -> f64 {
        let size = self.look.theme.prop("toolbar-size");
        size.and_then(|s| s.parse().ok()).unwrap_or(draw::BAR)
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
            None if tab.installing.is_some() => format!("install-{t}"),
            None if tab.is_history() => format!("sought-{n}"),
            None if tab.is_ours() && address::is_blank(&tab.url) => {
                if self.at(n).is_some_and(|w| w.is_phone) {
                    return;
                }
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
        if std::mem::take(&mut window.is_compact) {
            self.draw(n);
        }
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
                    note: "Open website".into(),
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
                        "sf:bookmark.fill fd:starred"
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
        // On a phone, they are as wide as the window.
        let is_new = self
            .at(n)
            .is_some_and(|w| w.guesses.is_empty() && !w.is_phone)
            && !guesses.is_empty();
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
                window.parts.foot.clear();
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
                self.open_new(name == "private", seat);
            }
            "open-file" => {
                let props = [
                    val("mode", "open"),
                    val("parent", format!("w-{n}")),
                    val(
                        "filters",
                        "Web pages and images:*.html *.htm *.xhtml *.svg *.png *.jpg *.gif *.webp *.pdf **.txt;All files:*",
                    ),
                ];
                self.page(|page| page.put("file-dialog", &format!("file-{n}"), &props));
            }
            "address" => self.focus_address(n, seat),
            "close-tab" => {
                let Some(t) = front else {
                    return true;
                };
                if !self.tabs[&t].is_pinned {
                    self.close_tab(t);
                    return true;
                }
                // Those that are pinned stay, so it goes on to the others, or closes all.
                let next = self.at(n).and_then(|w| w.tabs.get(self.pinned(n)).copied());
                match next {
                    Some(t) => {
                        self.choose(n, t);
                        self.focus_page(t, seat);
                    }
                    None => self.close_window(n),
                }
            }
            "pin" => {
                if let Some(t) = front {
                    self.pin(t, !self.tabs[&t].is_pinned);
                }
            }
            "all-tabs" => {
                let seat = (!seat.is_empty()).then(|| val("seat", seat));
                let id = format!("tabs-{n}");
                self.page(|page| page.message("overview", &id, seat.as_slice()));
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
            "share" => {
                let page = front.and_then(|t| self.tabs.get(&t));
                let page = page.filter(|tab| !tab.is_ours() && !address::is_blank(&tab.url));
                if let Some(tab) = page {
                    let what = vec![
                        val("url", tab.url.as_str()),
                        val("title", tab.title.as_str()),
                    ];
                    let (id, window) = (format!("share-{n}"), format!("w-{n}"));
                    self.page(|page| share::ask(&id, &window, what, seat, page));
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
                let is_full = self.at(n).is_some_and(|w| w.is_full);
                self.page(|page| page.toggle_full(&format!("w-{n}"), is_full));
            }
            "toolbar" => {
                let seat: Vec<Prop> = (!seat.is_empty())
                    .then(|| val("seat", seat))
                    .into_iter()
                    .collect();
                self.page(|page| page.message("customize", &format!("bar-top-{n}"), &seat));
            }
            "downloads" => self.open_path(&self.downloads_folder()),
            "settings" => self.show_settings(seat),
            "sidebar" => {
                let value = (!self.settings.is("tabs-at-the-side")).to_string();
                self.settings.set("tabs-at-the-side", &value, &self.out);
                self.follow_settings();
            }
            "install" if !is_private => {
                if let Some(t) = front {
                    self.begin_app(t, seat);
                }
            }
            "install" => {}
            "again" => self.again(),
            "get-component" | "stop-component" | "component-info" | "show-components" => {
                self.installer.act(name, &self.out);
                self.draw_all();
            }
            "undo" | "redo" | "cut" | "copy" | "paste" if edit(name, &[]) => {}
            "paste-plain" if edit("paste", &[flag("plain")]) => {}
            "select-all" if edit("select", &[val("by", "all")]) => {}
            _ => {
                let Some(t) = front else {
                    return false;
                };
                if self.choose_words(t, name, seat, false) {
                    return true;
                }
                return self.act_on(t, name, seat);
            }
        }
        true
    }

    // What can be done with the text of a page, see `words.rs` of `byo-webview`

    pub fn here(&self, t: u64, seat: &str) -> Option<Here> {
        let tab = self.tabs.get(&t).filter(|tab| tab.view.is_some())?;
        Some(Here {
            t,
            seat: seat.to_owned(),
            window: Some(format!("w-{}", tab.window)),
            can_change: tab.takes_text(),
            is_private: self.at(tab.window).is_some_and(|w| w.is_private),
            ime: tab.ime.clone().unwrap_or(Value::Empty),
        })
    }

    fn carry_out(&mut self, t: u64, all: Vec<Do>, seat: &str) {
        for one in all {
            match one {
                Do::Page(name, values) => self.view(t, name, values),
                Do::Write(number, place, props) => {
                    self.request("write", &place, &props, Asked::Write(number));
                }
                // There is no text with that number.
                Do::Share(app, props) => self.request("share", app, &props, Asked::Write(0)),
                Do::Copy(text) => {
                    let items = vec![(exchange::PLAIN.to_owned(), text.into_bytes())];
                    self.copy(items, false, seat);
                }
            }
        }
    }

    /// Something of a menu that is about the text. Returns whether it is known. `is_context` is for the menu of the
    /// right button.
    fn choose_words(&mut self, t: u64, name: &str, seat: &str, is_context: bool) -> bool {
        let Some(here) = self.here(t, seat) else {
            return false;
        };
        let Some(all) = self.words.chosen(&here, name, is_context) else {
            return false;
        };
        if !is_context {
            self.put_spot_at_text(t);
        }
        self.carry_out(t, all, seat);
        true
    }

    /// Where the caret is, or else where something was selected
    fn put_spot_at_text(&self, t: u64) {
        let Some(tab) = self.tabs.get(&t) else {
            return;
        };
        match tab.pointer {
            _ if tab.takes_text() => self.put_spot_at_caret(t),
            Some((x, y)) => self.put_spot(t, x, y, 1.0, 1.0),
            None => self.put_spot(t, 0.0, 0.0, 1.0, 1.0),
        }
    }

    /// Something for the page itself
    fn act_on(&mut self, t: u64, name: &str, seat: &str) -> bool {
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

    /// Something happens with the download of the engine.
    pub fn component_says(&mut self, news: component::News) {
        match self.installer.hear(news, &self.out) {
            component::Heard::Nothing => {}
            component::Heard::Changed => self.draw_all(),
            component::Heard::Installed => self.again(),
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

    // Settings

    pub fn show_settings(&mut self, seat: &str) {
        self.settings.show(seat, &self.out);
    }

    /// One of them has changed.
    fn follow_settings(&mut self) {
        self.settings.get("search").clone_into(&mut self.search);
        self.suggests = self.settings.is("suggestions");
        self.blocks_popups = self.settings.is("block-pop-ups");
        self.has_scripts = self.settings.is("scripts");
        self.look.is_plain = self.settings.get("page-controls") == "plain";
        self.has_sidebar = self.settings.is("tabs-at-the-side");
        self.swipes = Style::of(self.settings.get("swipe"));
        self.apply();
        self.draw_all();
    }

    fn downloads_folder(&self) -> PathBuf {
        let own = self.settings.folder("downloads");
        own.unwrap_or_else(exchange::downloads_folder)
    }

    /// A window with what people want new ones to have
    fn open_new(&mut self, is_private: bool, seat: &str) {
        let n = self.open_window(is_private);
        let has_page = !is_private && self.settings.get("start") == "page";
        let page = address::meant(self.settings.get("start-page")).filter(|_| has_page);
        self.open(n, page.as_deref(), seat);
    }

    /// The first window, which can have the tabs of the last time
    pub fn open_first(&mut self, is_private: bool) {
        let is_before = self.settings.get("start") == "before" && !self.places.before.is_empty();
        if is_private || !is_before {
            return self.open_new(is_private, "");
        }
        let n = self.open_window(false);
        self.restore(n, "");
    }

    fn apply(&self) {
        self.tell("set_blocks_pop_ups", record! { blocks: self.blocks_popups });
        self.tell(
            "set_scripting_enabled",
            record! { enabled: self.has_scripts },
        );
    }

    // Apps from websites

    /// Ask the website first, which takes a while.
    fn begin_app(&mut self, t: u64, seat: &str) {
        self.end_app(t);
        let number = self.id();
        let Some(tab) = self.tabs.get_mut(&t).filter(|tab| tab.view.is_some()) else {
            return;
        };
        tab.installing = Some(Installing {
            number,
            name: String::new(),
            found: None,
            icon: None,
            is_there: false,
            port: None,
            since: None,
        });
        (self.examine)(number, tab.url.clone(), tab.title.clone());
        self.draw_tab(t);
        self.focus_page(t, seat);
    }

    fn end_app(&mut self, t: u64) {
        let old = self.tabs.get_mut(&t).and_then(|tab| tab.installing.take());
        self.draw_tab(t);
        let Some(old) = old else {
            return;
        };
        if let Some(port) = old.port {
            self.tell_choice(port, false);
        }
        if let Some(icon) = old.icon {
            self.out.lock().forget(icon);
        }
    }

    /// A page hears whether someone wanted to have it as an app, and nothing else about it.
    fn tell_choice(&self, port: u64, is_accepted: bool) {
        if let Some(engine) = &self.engine {
            let message = serde_json::json!({ "kind": "choice", "accepted": is_accepted });
            engine.tell_page(port, &message);
        }
    }

    /// A script of ours in a page says something, see `bridge.rs`. Here, that is only that it wants to be installed.
    pub fn script_says(&mut self, news: News) {
        let installing = self.tabs.values_mut();
        let mut installing = installing.filter_map(|tab| tab.installing.as_mut());
        match news {
            News::Gone => installing.for_each(|i| i.port = None),
            News::Said(said) if said.what == What::Closed => {
                if let Some(old) = installing.find(|i| i.port == Some(said.port)) {
                    old.port = None;
                }
            }
            News::Said(said) if said.what == What::Install => {
                let tab = self.tab_of(said.view).filter(|t| self.may_offer(*t, &said));
                let Some(t) = tab else {
                    return self.tell_choice(said.port, false);
                };
                self.begin_app(t, "");
                if let Some(tab) = self.tabs.get_mut(&t)
                    && let Some(installing) = &mut tab.installing
                {
                    installing.port = Some(said.port);
                }
            }
            News::Said(_) => {}
        }
    }

    /// Whether a page can ask that now: someone looks at it, and has just done something there. The page could say that
    /// itself, so we have to know it.
    fn may_offer(&mut self, t: u64, said: &Said) -> bool {
        let Some(tab) = self.tabs.get_mut(&t) else {
            return false;
        };
        // Once for each press
        let touched = tab.touched.take();
        let is_new = touched.is_some_and(|then| then.elapsed() < JUST_NOW);
        let is_free = tab.installing.is_none() && tab.asks.is_empty();
        let urls = Url::parse(&said.url).zip(Url::parse(&tab.url));
        let is_same = urls.is_some_and(|(a, b)| a.is_safe() && a.has_same_origin(&b));
        let window = tab.window;
        let window = self.at(window);
        let is_seen = window.is_some_and(|w| w.active == t && !w.is_private);
        is_new && is_free && is_same && is_seen
    }

    /// The website has answered.
    pub fn examined(&mut self, number: u64, result: Result<Found, String>) {
        let mut tabs = self.tabs.iter_mut();
        let found = tabs.find_map(|(t, tab)| {
            let installing = tab.installing.as_mut()?;
            (installing.number == number).then_some((*t, installing))
        });
        let Some((t, installing)) = found else {
            return;
        };
        if let Ok(found) = &result {
            let old = self.store.of(&found.manifest);
            installing.is_there = old.is_some();
            // It may have been given another name.
            installing.name = old.map_or_else(|| found.manifest.name.clone(), |old| old.name);
            let picture = found.icon.as_deref();
            let picture = picture.and_then(|data| byo_kit::icons::decode(data, 128));
            installing.icon = picture.map(|p| self.out.lock().upload(&p));
        }
        installing.found = Some(result);
        installing.since = Some(Instant::now());
        self.draw_tab(t);
    }

    fn make_app(&mut self, t: u64, seat: &str) {
        let installing = self.tabs.get(&t).and_then(|tab| tab.installing.as_ref());
        let Some(installing) = installing else {
            return;
        };
        let Some(Ok(found)) = &installing.found else {
            return;
        };
        let is_early = installing.since.is_some_and(|s| s.elapsed() < CALM);
        if installing.port.is_some() && is_early {
            return;
        }
        let props = match self.store.install(found, &installing.name) {
            Ok(app) => [
                val("app", "Browser"),
                val("app-id", APP),
                val(
                    "summary",
                    format!("“{}” is now installed as an app", app.name),
                ),
                val(
                    "body",
                    "To remove it, open it and choose File > Remove App…",
                ),
            ],
            Err(error) => {
                let error = Err(format!("The app can’t be installed: {error}"));
                if let Some(tab) = self.tabs.get_mut(&t)
                    && let Some(installing) = &mut tab.installing
                {
                    installing.found = Some(error);
                }
                return self.draw_tab(t);
            }
        };
        self.page(|page| page.put("notification", &format!("installed-{t}"), &props));
        let installing = self.tabs.get_mut(&t).and_then(|t| t.installing.as_mut());
        if let Some(port) = installing.and_then(|i| i.port.take()) {
            self.tell_choice(port, true);
        }
        self.end_app(t);
        self.focus_page(t, seat);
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
            page: url.clone(),
        };
        self.entries = fits.map(entry).collect();
        match self.entries.len() {
            0 => self.wonder(
                t,
                Ask::Note(format!("No passwords saved for {}", address::site(&url))),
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
        let Some(Entry { id, name, page, .. }) = self.entries.get(at) else {
            return;
        };
        if address::parts(&tab.url) != address::parts(page) {
            // The page has gone somewhere else while the menu was open.
            return;
        }
        if tab.is_secret() {
            let props = [val("id", &**id), val("field", "password")];
            let asked = Asked::Secret(t, page.clone());
            return self.request("secret", "passwords:all", &props, asked);
        }
        if !tab.takes_text() {
            return self.wonder(
                t,
                Ask::Note("Select the user name or password field first".into()),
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
        let (entry, page) = (id.clone(), page.clone());
        if let Some(tab) = self.tabs.get_mut(&t) {
            tab.filling = Some(Filling {
                entry,
                page,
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
            let asked = Asked::Secret(t, filling.page);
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
            Asked::Write(number) => {
                let page = self.words.page_of(number);
                if let Some(here) = page.and_then(|(t, seat)| self.here(t, &seat)) {
                    let all = self.words.written(&here, number, props);
                    self.carry_out(here.t, all, &here.seat);
                }
            }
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
                let text = exchange::copied(props)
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
                if let Some(data) = exchange::copied(props) {
                    found.push(exchange::representation(kind, data));
                }
                self.read_copied(request, owner, left, found);
            }
            Asked::Unlock(t, seat) => {
                if error.is_some_and(|e| e != "cancelled") {
                    return self
                        .wonder(t, Ask::Note("The password service isn’t available".into()));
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

    fn open_path(&mut self, path: &Path) {
        self.open_outside(&[val("paths", path.to_string_lossy())], None);
    }

    /// Something about a download that isn't done here
    fn grant(&mut self, wish: Wish) {
        match wish {
            Wish::Tell(name, values) => self.tell(name, values),
            Wish::Open(path) => self.open_path(&path),
        }
    }

    fn open_outside(&mut self, props: &[Prop], request: Option<u64>) {
        match self.opener.clone() {
            Some(opener) => self.request("open", &opener, props, Asked::Opened(request)),
            None => self.answered(Asked::Opened(request), &[val("error", "unhandled")]),
        }
    }

    // The clipboard

    fn copy(&mut self, items: Vec<Item>, is_primary: bool, seat: &str) {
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
            (Ask::Crashed, "yes") => {
                self.stay();
                self.view(t, "view_reload", record! { bypass_cache: "No" });
            }
            (Ask::Crashed, _) => return self.drop_tab(t),
            (Ask::Leave(_), "no") => self.stay(),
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
        // There is only one engine.
        if let Some(answer) = self.words.spell(0, name, value) {
            if let Some((message, values)) = answer {
                self.tell(message, values);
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
                let items = exchange::items(value);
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
                            exchange::representation(
                                kind.split(';').next().unwrap_or(kind),
                                data.clone(),
                            )
                        })
                        .collect();
                    return self.read_copied(request, String::new(), Vec::new(), found);
                }
                match self.others.iter().rev().find(|o| !o.is_primary) {
                    Some(other) => {
                        let types = other.types.clone();
                        let left = exchange::COPIED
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
                    val("folder", self.downloads_folder().to_string_lossy()),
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
            "download_added" | "download_updated" => {
                let mut page = Page::new(());
                self.downloads.is_seen = !self.windows.is_empty();
                let wish = self.downloads.update(value.get("download"), &mut page);
                page.send(&self.out);
                wish.into_iter().for_each(|wish| self.grant(wish));
            }
            "download_removed" => {
                let mut page = Page::new(());
                self.downloads.forget(value.get("id").id(), &mut page);
                page.send(&self.out);
            }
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
            _ => {
                if let Some((message, values)) = exchange::app_refusal(name, value) {
                    self.tell(message, values);
                }
            }
        }
    }

    fn load(&mut self, t: u64, value: &Value) {
        let navigation = value.get("navigation");
        if !navigation.exists() {
            return self.go(t, &value.get("url").text());
        }
        if let Some(tab) = self.tabs.get_mut(&t) {
            tab.url = navigation.get("url").text();
            let n = tab.window;
            if let Some(window) = self.window(n) {
                window.expand();
            }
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
        if let Some((message, values)) = exchange::refusal(view, name, value) {
            self.tell(message, values);
        }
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
            "view_accept_presented_backing_store" => self.new_frame(t, value.get("damage_rect")),
            "view_top_level_navigation_commit" => self.leaves(t, true),
            "view_browser_history_traversal_complete" => {
                if let Some(swipe) = &mut tab.swipe {
                    swipe.arrives(false, Instant::now());
                }
            }
            "view_finish_handling_mouse_event" => {
                let is_free = value.get("result").is("NothingToScroll");
                self.page_has_scrolled(t, value.get("input_id").id(), is_free);
            }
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
                let is_other = before.0 != after.0;
                let (was_loading, is_loading) = (before.2, after.2);
                let (takes_text, is_secret) = (tab.takes_text(), tab.is_secret());
                if is_other && !was_loading && !is_loading {
                    // It has done that by itself, without a new document.
                    self.leaves(t, false);
                }
                if !is_loading && (was_loading || is_other) {
                    self.learn_step(t);
                }
                if old != (takes_text, is_secret) {
                    self.page(|page| {
                        page.patch(
                            "view",
                            &format!("page-{t}"),
                            &crate::cards::input(takes_text, is_secret),
                        )
                    });
                    // The engine shows the menu before it says what is typed in the field that was pressed.
                    let about = self.tabs.get(&t).and_then(|tab| tab.about.as_ref());
                    if about.is_some_and(|about| about.get("is_editable").flag()) {
                        self.show_context(t);
                    }
                }
                if before != after || old != (takes_text, is_secret) {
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
                let picture = picture.map(|p| std::rc::Rc::new(p.shrink(32)));
                let new = picture.as_ref().map(|p| self.out.lock().upload(p));
                if let Some(tab) = self.tabs.get_mut(&t) {
                    tab.icon_picture = picture;
                }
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
                // It is about this page, not the other one.
                self.swipe_back(t);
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
                self.end_swipe(t);
                self.words.forget(t);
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
                                val("height", format!("{:.0}", height + self.bar_height())),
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
            "view_selected_text" => {
                if let Some(here) = self.here(t, "") {
                    let all = self.words.selected(&here, value);
                    self.carry_out(t, all, "");
                }
            }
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

    /// A page has drawn something.
    fn new_frame(&mut self, t: u64, damage: &Value) {
        let now = Instant::now();
        let Some(tab) = self.tabs.get_mut(&t) else {
            return;
        };
        let is_new = tab.past.is_new();
        if let Some(swipe) = &mut tab.swipe
            && swipe.keeps(now)
        {
            swipe.has_frame = true;
            return;
        }
        let is_done = tab.swipe.as_ref().is_some_and(|swipe| swipe.is_done(now));
        self.show_frame(t, Some(damage));
        if is_done {
            self.end_swipe(t);
        }
        if is_new {
            self.learn_step(t);
        }
    }

    /// Without `damage`, all of it may be different.
    fn show_frame(&mut self, t: u64, damage: Option<&Value>) {
        let Some(tab) = self.tabs.get_mut(&t) else {
            return;
        };
        // The first one is new for the compositor, whatever has changed.
        let damage = damage.filter(|_| tab.has_picture);
        let Some(props) = tab.frames.show(damage) else {
            return;
        };
        let is_new = !std::mem::replace(&mut tab.has_picture, true);
        let (size, ratio) = (tab.frames.size, tab.frames.ratio);
        let is_other = tab.shown.replace((size, ratio)) != Some((size, ratio));
        let id = format!("pixels-{t}");
        let picture = [
            val("class", swipe::PICTURE),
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
                    // Fingers may move it, which its class says.
                    page.patch("view", &format!("picture-{t}"), &picture[1..]);
                }
            }
        });
        if is_new {
            // There is something in front of it until then.
            self.draw_tab(t);
        }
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
            Some(((props, pixels), hotspot)) => {
                tab.cursor = Some(pixels);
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
                crate::cards::options("", t, value.get("items").list(), page)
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
        props.extend(exchange::filters(value).map(|f| val("filters", f)));
        self.page(|page| page.put("file-dialog", "pick", &props));
    }

    fn picked_files(&mut self, paths: &str) {
        self.page(|page| page.remove("file-dialog", "pick"));
        let Some(t) = self.picking.take() else {
            return;
        };
        let files = exchange::chosen_files(paths);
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
        self.show_context(t);
    }

    fn show_context(&mut self, t: u64) {
        let about = self.tabs.get(&t).and_then(|tab| tab.about.clone());
        let Some((request, here)) = about.zip(self.here(t, "")) else {
            return;
        };
        let tab = self.tabs.get_mut(&t);
        if tab.is_some_and(|tab| tab.fingers.delays(&request)) {
            return;
        }
        let words = self.words.menu(&here, &request);
        let at = [val("at", format!("spot-{t}"))];
        self.page(|page| {
            page.put_with("popup", &format!("context-{t}"), &at, |page| {
                draw::context(self, t, &request, &words, page)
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
        if self.choose_words(t, name, seat, true) {
            return true;
        }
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
            "link-share" => {
                let n = self.tabs[&t].window;
                let what = vec![val("url", link.get("url").text())];
                let (id, window) = (format!("share-{n}"), format!("w-{n}"));
                self.page(|page| share::ask(&id, &window, what, seat, page));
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
            let mut props = exchange::player(state, "Browser", APP);
            self.player = frames::picture(state.get("artwork")).map(|p| self.out.lock().upload(&p));
            props.extend(self.player.as_ref().map(|image| image.prop("image")));
            self.page(|page| page.put("media-player", "player", &props));
        }
        if let Some(old) = old {
            self.out.lock().forget(old);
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
            // What is on that key together with Shift depends on the keyboard.
            Some("Backslash")
                if has_command && has(props, "mod-shift") && !has(props, "mod-alt") =>
            {
                Some("all-tabs")
            }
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
        let other = match (self.keys == KeyStyle::Mac, platform::HAS_MAC_KEYS) {
            _ if !is_down => None,
            (true, false) => mac_keys::translate(props, false).map(|o| o.props()),
            (false, true) => keys::for_a_mac(props),
            _ => None,
        };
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

    /// The place for the page of a tab has another size. It has none while nobody sees it.
    fn resized(&mut self, t: u64, props: &[Prop]) {
        let side = |name| number(props, name).unwrap_or(0.0);
        let (space, ratio) = ((side("width"), side("height")), side("scale").max(0.1));
        let Some(tab) = self
            .tabs
            .get_mut(&t)
            .filter(|_| space.0 >= 1.0 && space.1 >= 1.0)
        else {
            return;
        };
        let n = tab.window;
        tab.space = Some((space, ratio));
        if self.front(n) != Some(t) {
            return self.fit(t);
        }
        let Some(window) = self.window(n) else {
            return;
        };
        (window.space, window.ratio) = (space, ratio);
        // The others have the same size once they are shown.
        for other in window.tabs.clone() {
            if other != t
                && let Some(tab) = self.tabs.get_mut(&other)
            {
                tab.space = None;
            }
            self.fit(other);
        }
        self.draw(n);
    }

    /// Returns the answer to an event of a page.
    fn page_event(&mut self, t: u64, kind: &str, props: &[Prop]) -> Vec<Prop> {
        let window = self.tabs.get(&t).and_then(|tab| self.at(tab.window));
        let is_phone = window.is_some_and(|w| w.is_phone);
        let Some(tab) = self.tabs.get_mut(&t) else {
            return vec![val("handled", "false")];
        };
        tab.fingers.is_phone = is_phone;
        let Some(outcome) = tab.fingers.follow(kind, props) else {
            return match kind {
                "pointercancel" => self.mouse_event(t, "pointerup", &keys::cancelled(props), None),
                _ => self.mouse_event(t, kind, props, None),
            };
        };
        // A finger is made into a mouse for the page.
        for step in outcome.steps {
            self.mouse_event(t, step.kind, &step.props, step.count);
        }
        if outcome.shows_menu {
            self.show_context(t);
        }
        let mut answer = vec![val("handled", "true")];
        answer.extend(outcome.captures.then(|| flag("capture")));
        answer
    }

    /// What someone does in a page, besides what fingers mean. `clicks` is how many presses in a row this is, if that is
    /// known.
    fn mouse_event(
        &mut self,
        t: u64,
        kind: &str,
        props: &[Prop],
        clicks: Option<i32>,
    ) -> Vec<Prop> {
        let handled = |is: bool| vec![val("handled", is.to_string())];
        let ratio = self.ratio(t);
        let Some(tab) = self.tabs.get_mut(&t) else {
            return handled(false);
        };
        let n = tab.window;
        if matches!(kind, "pointerdown" | "keydown") {
            tab.touched = Some(Instant::now());
        }
        let seat = get(props, "seat").unwrap_or_default().to_owned();
        let mouse = match kind {
            "pointerdown" => "MouseDown",
            "pointerup" => "MouseUp",
            "pointermove" => "MouseMove",
            "pointerleave" => "MouseLeave",
            "keydown" | "keyup" => return handled(self.key(t, kind, props)),
            "scroll" => {
                if !self.scroll(t, props) {
                    return handled(true);
                }
                let by = number(props, "delta-y").unwrap_or(0.0);
                if self.window(n).is_some_and(|w| w.has_scrolled(by)) {
                    self.draw(n);
                }
                return handled(true);
            }
            "pinch" => {
                let event = keys::pinch(props, ratio);
                let is_known = event.is_some();
                if let Some(event) = event {
                    self.view(t, "view_enqueue_pinch_event", record! { event: event });
                }
                return handled(is_known);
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
        let clicks = clicks.unwrap_or_else(|| match kind {
            "pointerdown" => tab.count(props, Instant::now()),
            "pointerup" => tab.press.map_or(1, |(.., count)| count),
            _ => 0,
        });
        if matches!(kind, "pointerdown" | "pointerup") {
            tab.pointer = number(props, "x").zip(number(props, "y"));
        }
        if kind == "pointerdown" {
            if number(props, "button") == Some(2.0)
                && let Some(here) = self.here(t, &seat)
            {
                self.words.pressed(&here);
            }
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
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window => return handled(true),
            Heard::Changed { .. } => {
                self.follow_settings();
                return handled(true);
            }
        }
        if self.installer.event(kind, id, &self.out) {
            self.draw_all();
            return handled(true);
        }
        if self.words.setting(id, props) {
            return handled(true);
        }
        match (id, kind) {
            ("main", _) => return handled(self.app_event(kind, props, seat)),
            ("player", _) => {
                if kind == "activate" {
                    let loud = self.tabs.iter().find(|(_, tab)| tab.is_loud);
                    let loud = loud.map(|(t, _)| *t);
                    if let Some(t) = loud {
                        self.show(t);
                    }
                    return handled(loud.is_some());
                }
                let Some(action) = exchange::media_action(kind) else {
                    return handled(false);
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
            _ => {}
        }
        let Some((name, n)) = split(id) else {
            return handled(false);
        };
        if let Some(all) = self.words.event(name, n, kind, props) {
            self.carry_out(n, all, seat);
            return handled(true);
        }
        if name.starts_with("tab-") {
            return handled(self.tab_event(n, kind, props, seat));
        }
        let is_known = match (name, kind) {
            ("page", _) => return self.page_event(n, kind, props),
            ("edge", _) => return self.edge_event(n, Side::Back, kind, props),
            ("edge-end", _) => return self.edge_event(n, Side::Forward, kind, props),
            ("foot-small", "pointerdown") => {
                if let Some(window) = self.window(n) {
                    window.expand();
                }
                self.draw(n);
                true
            }
            ("w", _) => self.window_event(n, kind, props, seat),
            ("body", "keydown") => self.body_key(n, props, seat),
            ("tabs", _) => self.tabs_event(n, kind, props, seat),
            ("stage", "resize") => {
                self.resized(n, props);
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
            ("share", "done" | "close") => {
                self.page(|page| page.remove("share", id));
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
            ("installed", "activate" | "close") => {
                self.page(|page| page.remove("notification", id));
                true
            }
            ("app-name", "input" | "change") => {
                if let Some(tab) = self.tabs.get_mut(&n)
                    && let Some(installing) = &mut tab.installing
                {
                    value.clone_into(&mut installing.name);
                }
                if has(props, "entered") {
                    self.make_app(n, seat);
                }
                true
            }
            ("add-app", "press") => {
                self.make_app(n, seat);
                true
            }
            ("no-app", "press") => {
                self.end_app(n);
                self.focus_page(n, seat);
                true
            }
            ("install", "keydown") => {
                match get(props, "key") {
                    Some("Enter") => self.make_app(n, seat),
                    Some("Escape") => {
                        self.end_app(n);
                        self.focus_page(n, seat);
                    }
                    _ => return handled(false),
                }
                true
            }
            ("load" | "done" | "view" | "where", _) => {
                let mut page = Page::new(());
                let wishes = self.downloads.event(name, n, kind, &mut page);
                page.send(&self.out);
                wishes.into_iter().for_each(|wish| self.grant(wish));
                true
            }
            _ => return handled(self.press(name, n, kind, value, seat)),
        };
        handled(is_known)
    }

    /// A finger at an edge of a page on a phone, which goes back or forward in the history. One that is only pressed there
    /// is for the page.
    fn edge_event(&mut self, n: u64, side: Side, kind: &str, props: &[Prop]) -> Vec<Prop> {
        let now = Instant::now();
        let seat = get(props, "seat").unwrap_or_default();
        let at = |name| number(props, name).unwrap_or(0.0);
        let at = Point {
            x: at("x"),
            y: at("y"),
        };
        let mut answer = vec![val("handled", "true")];
        let Some(window) = self.window(n) else {
            return answer;
        };
        let (t, width) = (window.active, window.space.0);
        if kind == "pointerdown" {
            window.edge = Some(phone::Finger::new(at));
            answer.push(flag("capture"));
            return answer;
        }
        let Some(finger) = &mut window.edge else {
            return answer;
        };
        let by = match kind {
            "pointercancel" => Point::default(),
            _ => finger.go(at, now),
        };
        if finger.is_swiping {
            self.swipe_by(t, by, now);
        } else if kind != "pointercancel" && side.is_way(finger.moved) {
            finger.is_swiping = true;
            let (moved, track) = (finger.moved, std::mem::take(&mut finger.track));
            self.begin_swipe(t, side, at.y, moved, track);
        }
        if kind == "pointermove" {
            return answer;
        }
        let Some(finger) = self.window(n).and_then(|w| w.edge.take()) else {
            return answer;
        };
        if finger.is_swiping {
            self.let_go(t, now, kind == "pointerup", seat);
        } else if kind == "pointerup" && finger.is_press() {
            // Where that is on the page
            let start = match side {
                Side::Back => 0.0,
                Side::Forward => width - phone::EDGE,
            };
            let others = props.iter().filter(|p| p.key() != "x").cloned();
            let mut props: Vec<Prop> = others.collect();
            props.push(val("x", (at.x + start).to_string()));
            for kind in ["pointerdown", "pointerup"] {
                self.page_event(t, kind, &props);
            }
        }
        answer
    }

    // Going back and forward with fingers, see `swipe.rs`

    /// The engine hears of something that scrolls. Returns what it will call its answer.
    fn turn_wheel(&mut self, t: u64, props: &[Prop], is_elastic: bool) -> u64 {
        let ratio = self.ratio(t);
        let id = self.id();
        self.view(
            t,
            "view_enqueue_mouse_event",
            record! { input_id: id, event: keys::wheel(props, ratio, is_elastic) },
        );
        id
    }

    /// Something scrolls in a page, unless fingers go to another one. The page gets the first step to the side, and says
    /// whether it can do anything with it. Returns whether the content may move.
    fn scroll(&mut self, t: u64, props: &[Prop]) -> bool {
        let now = Instant::now();
        let seat = get(props, "seat").unwrap_or_default();
        let is_elastic = !self.look.theme.has_hard_ends();
        let by = |name| number(props, name).unwrap_or(0.0);
        let by = Point {
            x: by("delta-x"),
            y: by("delta-y"),
        };
        let Some(tab) = self.tabs.get(&t) else {
            return false;
        };
        // On a phone, a finger has to come from the edge, as pages there have a lot that moves to the side.
        let is_phone = self.at(tab.window).is_some_and(|w| w.is_phone);
        let may = tab.view.is_some()
            && tab.asks.is_empty()
            && !(is_phone && get(props, "pointer-type") == Some("touch"));
        let Some(tab) = self.tabs.get_mut(&t) else {
            return false;
        };
        let feel = std::mem::take(&mut tab.feel);
        match (get(props, "phase"), feel) {
            (Some("move"), Feel::Swipe) => {
                tab.feel = Feel::Swipe;
                self.swipe_by(t, by, now);
                return false;
            }
            (Some("end" | "momentum"), Feel::Swipe) => {
                tab.feel = Feel::Over;
                self.let_go(t, now, true, seat);
                return false;
            }
            (Some("end" | "momentum"), Feel::Over) => {
                tab.feel = Feel::Over;
                return false;
            }
            (Some("move"), Feel::Page) => tab.feel = Feel::Page,
            // They are only put there.
            (Some("move"), feel) if by == Point::default() => tab.feel = feel,
            (Some(phase), Feel::Asked(mut begun)) if begun.over.is_none() || phase != "move" => {
                match phase {
                    "move" => begun.add(by, now),
                    _ => begun.over = begun.over.or(Some(now)),
                }
                tab.feel = Feel::Asked(begun);
            }
            (Some("move"), feel) if may => {
                let mut begun = match feel {
                    Feel::Unsure(begun) => begun,
                    _ => Begun::new(props),
                };
                begun.add(by, now);
                match begun.is_sideways() {
                    None => tab.feel = Feel::Unsure(begun),
                    Some(false) => {
                        tab.feel = Feel::Page;
                        self.pass_on(t, &begun.step(), is_elastic);
                    }
                    Some(true) => {
                        tab.fingers.is_news(props, true);
                        // It only answers to fingers, even if nothing goes further than its ends.
                        begun.input = self.turn_wheel(t, &begun.step(), true);
                        if !is_elastic {
                            self.turn_wheel(t, &begun.end(), true);
                        }
                        if let Some(tab) = self.tabs.get_mut(&t) {
                            tab.feel = Feel::Asked(begun);
                        }
                    }
                }
                return true;
            }
            // That was all.
            (Some("end" | "momentum"), Feel::Unsure(begun)) => {
                self.pass_on(t, &begun.step(), is_elastic)
            }
            _ => {}
        }
        self.pass_on(t, props, is_elastic);
        true
    }

    fn pass_on(&mut self, t: u64, props: &[Prop], is_elastic: bool) {
        let Some(tab) = self.tabs.get_mut(&t) else {
            return;
        };
        if tab.fingers.is_news(props, is_elastic) {
            self.turn_wheel(t, props, is_elastic);
        }
    }

    /// The answer to a step. If the page `is_free`, nothing in it could go to that side, and it doesn't want it for
    /// itself either.
    fn page_has_scrolled(&mut self, t: u64, input: u64, is_free: bool) {
        let is_elastic = !self.look.theme.has_hard_ends();
        let Some(tab) = self.tabs.get_mut(&t) else {
            return;
        };
        let begun = match std::mem::take(&mut tab.feel) {
            Feel::Asked(begun) if begun.input == input => begun,
            other => {
                tab.feel = other;
                return;
            }
        };
        tab.feel = match (is_free, begun.over) {
            (true, None) => Feel::Swipe,
            (true, Some(_)) => Feel::Over,
            (false, None) => Feel::Page,
            (false, Some(_)) => Feel::Nothing,
        };
        if !is_free {
            return;
        }
        if is_elastic && begun.over.is_none() {
            self.turn_wheel(t, &begun.end(), true);
        }
        let (side, y, seat) = (begun.side(), begun.y(), begun.seat());
        self.begin_swipe(t, side, y, begun.moved, begun.track);
        if let Some(over) = begun.over {
            self.let_go(t, over, true, &seat);
        }
    }

    fn begin_swipe(&mut self, t: u64, side: Side, y: f64, moved: Point, track: Track) {
        let Some(tab) = self.tabs.get(&t) else {
            return;
        };
        match tab.swipe.as_ref().map(Swipe::is_going) {
            // The last one isn't done yet.
            Some(true) => return,
            Some(false) => self.end_swipe(t),
            None => {}
        }
        let Some(tab) = self.tabs.get(&t) else {
            return;
        };
        let can = match side {
            Side::Back => tab.can_back,
            Side::Forward => tab.can_forward,
        };
        let can = can && tab.asks.is_empty();
        let space = tab.space.or_else(|| {
            let window = self.at(tab.window)?;
            Some((window.space, window.ratio))
        });
        let width = space.map_or(0.0, |(space, _)| space.0);
        // Nothing can move that isn't there.
        let style = match tab.has_picture {
            true => self.swipes,
            false => Style::Arrow,
        };
        let step = match can && style == Style::Page {
            true => self.step_at(t, side.delta()),
            false => None,
        };
        let Some(tab) = self.tabs.get_mut(&t) else {
            return;
        };
        let (shot, icon) = step.map_or((None, None), |step| tab.past.find(step));
        let mut swipe = Swipe::new(side, style, can, (width, y)).with(moved, track);
        if let Some(icon) = icon.filter(|_| shot.is_none()) {
            swipe.icon = Some(self.out.lock().upload(&icon));
        }
        let mut page = Page::new(());
        swipe.begin(t, shot.as_deref(), &mut page);
        page.send(&self.out);
        tab.swipe = Some(swipe);
    }

    fn swipe_by(&mut self, t: u64, by: Point, now: Instant) {
        let swipe = self.tabs.get_mut(&t).and_then(|tab| tab.swipe.as_mut());
        let Some(swipe) = swipe.filter(|swipe| swipe.is_held()) else {
            return;
        };
        swipe.add(by, now);
        self.draw_swipe(t);
    }

    fn draw_swipe(&self, t: u64) {
        if let Some(swipe) = self.tabs.get(&t).and_then(|tab| tab.swipe.as_ref()) {
            let is_calm = self.look.theme.is_calm();
            self.page(|page| swipe.draw(t, is_calm, page));
        }
    }

    /// The fingers are gone.
    fn let_go(&mut self, t: u64, now: Instant, is_meant: bool, seat: &str) {
        let swipe = self.tabs.get_mut(&t).and_then(|tab| tab.swipe.as_mut());
        let Some(swipe) = swipe.filter(|swipe| swipe.is_held()) else {
            return;
        };
        let action = swipe.side.action();
        let goes = swipe.let_go(now, is_meant);
        self.draw_swipe(t);
        if goes {
            self.act_on(t, action, seat);
        }
    }

    /// The page stays, after all.
    fn swipe_back(&mut self, t: u64) {
        let swipe = self.tabs.get_mut(&t).and_then(|tab| tab.swipe.as_mut());
        if let Some(swipe) = swipe.filter(|swipe| swipe.is_going()) {
            swipe.come_back(Instant::now());
            self.draw_swipe(t);
        }
    }

    fn end_swipe(&mut self, t: u64) {
        let Some(mut swipe) = self.tabs.get_mut(&t).and_then(|tab| tab.swipe.take()) else {
            return;
        };
        if swipe.has_frame {
            self.show_frame(t, None);
        }
        self.page(|page| swipe.end(t, page));
        if let Some(icon) = swipe.icon.take() {
            self.out.lock().forget(icon);
        }
    }

    /// Returns when there is something to do again.
    pub fn go_on_swiping(&mut self, now: Instant) -> Option<Duration> {
        let swiped = self.tabs.iter().filter(|(_, tab)| tab.swipe.is_some());
        for t in swiped.map(|(t, _)| *t).collect::<Vec<_>>() {
            let Some(tab) = self.tabs.get_mut(&t) else {
                continue;
            };
            let is_loading = tab.is_loading;
            match tab.swipe.as_mut().map(|swipe| swipe.next(now, is_loading)) {
                Some(Next::End) => self.end_swipe(t),
                Some(Next::ComeBack) => self.swipe_back(t),
                _ => {}
            }
        }
        let swipes = self.tabs.values().filter_map(|tab| tab.swipe.as_ref());
        swipes.filter_map(|swipe| swipe.wait(now)).min()
    }

    /// Which page of the history is that far from the one that is shown, as the engine counts
    fn step_at(&self, t: u64, delta: i32) -> Option<i32> {
        let view = self.tabs.get(&t)?.view?;
        let engine = self.engine.as_ref()?;
        let answer = engine.ask(
            "view_history_step_at_delta",
            record! { view_id: view, delta: delta },
        )?;
        match answer.get("step") {
            Value::Optional(Some(step)) => Some(step.number() as i32),
            _ => None,
        }
    }

    fn learn_step(&mut self, t: u64) {
        let step = self.step_at(t, 0);
        if let Some(tab) = self.tabs.get_mut(&t) {
            tab.past.is_at(step);
        }
    }

    /// A page is about to be replaced by another one. What there is to see now is still the old one.
    fn leaves(&mut self, t: u64, is_document: bool) {
        let order = self.id();
        let has_shots = self.swipes == Style::Page;
        let Some(tab) = self.tabs.get_mut(&t) else {
            return;
        };
        let shot = (has_shots && tab.has_picture && !tab.past.is_new())
            .then(|| tab.frames.shot(swipe::WIDEST))
            .flatten();
        tab.past.leave(shot, tab.icon_picture.clone(), order);
        if let Some(swipe) = &mut tab.swipe {
            swipe.arrives(is_document, Instant::now());
        }
        swipe::trim(self.tabs.values_mut().map(|tab| &mut tab.past));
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
                // The overview has the focus as long as it is open.
                let t = self.front(n);
                if let Some(t) = t.filter(|_| !self.at(n).is_some_and(|w| w.has_overview)) {
                    self.focus_page(t, seat);
                }
            }
            "configure" => {
                let size = number(props, "width").zip(number(props, "height"));
                let is_full = get(props, "mode") == Some("fullscreen");
                let is_small = has(props, "minimized");
                let is_phone = byo_kit::device::says_phone(props);
                let Some(window) = self.window(n) else {
                    return false;
                };
                if let Some(size) = size {
                    window.size = size;
                }
                let was_full = std::mem::replace(&mut window.is_full, is_full);
                let was_small = std::mem::replace(&mut window.is_small, is_small);
                let was_phone = std::mem::replace(&mut window.is_phone, is_phone);
                window.expand();
                // A new window has begun with the keyboard.
                let is_away = is_phone
                    && !was_phone
                    && window.typed.is_none()
                    && std::mem::take(&mut window.is_addressing);
                let front = window.active;
                if let Some((width, height)) = size {
                    let size = [
                        val("width", width.to_string()),
                        val("height", height.to_string()),
                    ];
                    self.page(|page| page.patch("app-window", &format!("w-{n}"), &size));
                }
                if is_away {
                    self.page(|page| page.message("blur", &format!("address-{n}"), &[]));
                }
                if was_phone != is_phone {
                    self.draw(n);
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
                    let tabs = self.at(n).map(|w| w.tabs.clone()).unwrap_or_default();
                    tabs.into_iter().for_each(|t| self.see(t));
                }
            }
            _ => return false,
        }
        true
    }

    fn app_event(&mut self, kind: &str, props: &[Prop], seat: &str) -> bool {
        if self.windows.is_empty() && kind != "quit" {
            // It was only there for a download, and someone uses it again.
            self.is_quitting = false;
        }
        match kind {
            // Whoever asked shows the window in front, if there is one.
            "activate" if !self.windows.is_empty() => return false,
            "activate" => self.open_new(false, seat),
            "action" if get(props, "name") == Some("settings") => {
                self.show_settings(seat);
            }
            "action" => self.open_new(get(props, "name") == Some("private"), seat),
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
                    None => self.settings.close(&self.out),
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

    fn show_look(&self) {
        self.tell(
            "ui_info_changed",
            record! { info: crate::hub::info(&self.look, &[]) },
        );
        for (t, tab) in &self.tabs {
            if tab.view.is_some() {
                self.view(
                    *t,
                    "view_set_system_theme",
                    record! { theme: theme::theme(&self.look) },
                );
                self.view(*t, "view_update_interface_color_scheme", record! {});
            }
        }
    }

    /// Have pages look like the desktop, if that is different now.
    fn wear(&mut self) {
        if self.worn == self.look {
            return;
        }
        let before = std::mem::replace(&mut self.worn, self.look.clone());
        self.show_look();
        let sheet = self.look.sheet();
        let engine = self.engine.as_ref();
        if sheet == before.sheet() || !engine.is_some_and(|engine| engine.set_sheet(&sheet)) {
            return;
        }
        // Private pages never get it. One of the others is enough, best the oldest, which the engine surely knows.
        let is_private = |tab: &Tab| self.at(tab.window).is_some_and(|w| w.is_private);
        let tabs = self.tabs.iter();
        let open = tabs.filter(|(_, tab)| tab.view.is_some() && !is_private(tab));
        if let Some(t) = open.map(|(t, _)| *t).min() {
            let shortcut = record! { shortcut: extension::SIGNAL };
            self.view(t, "extension_command_activated", shortcut);
        }
    }

    /// An object of someone else
    fn observed(&mut self, kind: &str, id: &str, props: &[Prop], is_new: bool) {
        if self.words.learn(kind, id, props, is_new) {
            return self.draw_all();
        }
        match kind {
            // There are many of these, so pages only hear about them in `wear`.
            "appearance" | "theme" | "skin" => self.look.learn(kind, id, props, is_new),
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
                if let ("text-context", Some(("page", t))) = (kind.as_str(), split(&target)) {
                    return self.text_context(t, seq, get(&props, "seat").unwrap_or_default());
                }
                let answer = match (kind.as_str(), split(&target)) {
                    ("paste", _) => match self.copies.iter().find(|c| c.id == target) {
                        Some(copy) => exchange::paste(&copy.items, &props),
                        None => vec![val("error", "failed")],
                    },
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
            Command::Upsert { kind, id, props } => self.observed(&kind, &id, &props, true),
            Command::Patch { kind, id, props } => self.observed(&kind, &id, &props, false),
            Command::Destroy { kind, id } => match &*kind {
                "skin" => self.look.theme.forget(&kind, &id),
                "clipboard" => self.others.retain(|o| *o.id != *id),
                "opener" => self.opener = None,
                _ if self.words.forget_tool(&kind, &id) => self.draw_all(),
                _ => {}
            },
            _ => {}
        }
    }

    /// What is around the caret, for input methods, and what is selected, for dictionaries
    fn text_context(&mut self, t: u64, seq: u64, seat: &str) {
        let here = self.here(t, seat);
        if here.is_some() {
            self.put_spot_at_text(t);
        }
        let answer = match here.map(|here| self.words.context(&here, seq)) {
            Some(Ok(answer)) => answer,
            Some(Err(all)) => return self.carry_out(t, all, seat),
            None => vec![val("error", "unhandled")],
        };
        self.out
            .batch(|em| em.response("text-context", seq, &answer));
    }
}

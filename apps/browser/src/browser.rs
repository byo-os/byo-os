//! What is open, and what happens with it.

mod engine;
mod filling;
mod input;
mod suggest;
mod travel;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use byo::{Command, Prop};
use byo_kit::component::{self, Installer};
use byo_kit::findable::{self, Findable};
use byo_kit::keys::KeyStyle;
use byo_kit::objects::local;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_kit::settings::{Heard, Settings};
use byo_kit::share;
use byo_kit::tr;
use byo_web_app::fetch::Found;
use byo_web_app::store::Store;
use byo_webview::contents;
use byo_webview::url::Url;
use byo_webview::words::{Do, Here, Words};

use crate::asks::Ask;
use crate::bridge::{News, Said, What};
use crate::downloads::{Downloads, Wish};
use crate::exchange::{self, Item};
use crate::hub::Engine;
use crate::over::{self, Want};
use crate::places::{Mark, Open, Places, Tabs, Visited};
use crate::swipe::{self, Side, Style};
use crate::tab::{HISTORY, Installing, Tab};
use crate::theme::Look;
use crate::wire::Value;
use crate::{address, draw, extension, frames, phone, record, settings, theme};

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
    /// Bookmarks and history for `byo-search`, and when it was told last
    findable: Findable,
    offered: Option<Instant>,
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
        byo_kit::formats::observe(&out);
        out.batch(|em| {
            em.observe_many(&[
                "screen",
                "appearance",
                "theme",
                "skin",
                "key-bindings",
                "clipboard",
                "opener",
            ])?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let settings = Settings::new(
            byo_kit::here!(),
            settings::DOMAIN,
            APP,
            byo_kit::tr_later!("Browser"),
            &settings::CARDS,
        );
        settings.start(&out);
        let words = Words::new(out.clone(), client.clone());
        Self {
            findable: Findable::new(
                out.clone(),
                byo_kit::here!(),
                byo_kit::tr_later!("Browser"),
                "byo-browser",
            ),
            offered: None,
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
            downloads: Downloads::new("", tr!("Browser"), APP),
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
            tab.over.leave();
            (tab.past, tab.feel) = Default::default();
            tab.asks.clear();
            tab.is_loading = false;
            if let Some(installing) = &mut tab.installing {
                installing.port = None;
            }
        }
        if self.crashes.len() > 2 {
            self.trouble = Some(tr!("The browser engine crashed several times.").into());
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
        for (t, tab) in &mut self.tabs {
            page.patch("view", &format!("page-{t}"), &[Prop::remove("keep-awake")]);
            tab.draw_over(*t, &mut page);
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

    fn fit(&mut self, t: u64) {
        let Some(window) = self.tabs.get(&t).and_then(|tab| self.at(tab.window)) else {
            return;
        };
        let usual = (window.space, window.ratio);
        let Some(tab) = self.tabs.get_mut(&t) else {
            return;
        };
        let (space, ratio) = tab.space.unwrap_or(usual);
        tab.over.fit(space, tab.times());
        let bars = tab.over.taken();
        let side = |side: f64| (side * ratio).round() as i32;
        let (width, height) = (side(space.0 - bars.0), side(space.1 - bars.1));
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
        tab.over.wear(&self.look);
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
        let Some(mut tab) = self.tabs.remove(&t) else {
            return;
        };
        self.page(|page| tab.over.remove(page));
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
        let doing = self.window(n).map(|w| std::mem::take(&mut w.parts.doing));
        self.windows.retain(|(id, _)| *id != n);
        if self.windows.is_empty() {
            self.settings.close(&self.out);
        }
        self.page(|page| {
            page.remove("menu", &format!("bar-{n}"));
            doing.unwrap_or_default().end(page);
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

    /// Tell `byo-search` what can be found. Private windows leave nothing in `places`.
    fn offer(&mut self) {
        const MOST: usize = 1000;
        self.offered = Some(Instant::now());
        let marks = self.places.marks.iter().map(|m| findable::Item {
            key: format!("m {}", m.url),
            kind: "bookmark",
            title: m.title.clone(),
            text: m.url.clone(),
            uri: m.url.clone(),
            ..findable::Item::default()
        });
        let newest = self
            .places
            .newest(MOST)
            .into_iter()
            .filter(|p| !self.places.is_marked(&p.url));
        let pages = newest.map(|p| findable::Item {
            key: format!("h {}", p.url),
            kind: "history",
            title: if p.title.is_empty() {
                p.url.clone()
            } else {
                p.title.clone()
            },
            date: Some(p.time),
            text: p.url.clone(),
            uri: p.url.clone(),
            ..findable::Item::default()
        });
        // Longer ones aren't kept as they are, so they couldn't be opened.
        let items: Vec<findable::Item> =
            marks.chain(pages).filter(|i| i.uri.len() <= 200).collect();
        self.findable.set(items);
    }

    /// From time to time. Returns when to come back.
    pub fn tick(&mut self) -> Duration {
        self.wear();
        if self
            .offered
            .is_none_or(|at| at.elapsed() >= Duration::from_secs(60))
        {
            self.offer();
        }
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

    // The address field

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
                        format!(
                            "{}:*.html *.htm *.xhtml *.svg *.png *.jpg *.gif *.webp *.pdf *.txt;{}:*",
                            tr!("Web pages and images"),
                            tr!("All files")
                        ),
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
                self.offer();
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
        if name == "deselect" {
            let want = self.tabs.get_mut(&t).and_then(|tab| tab.over.deselect());
            self.carry(t, want.into_iter().collect());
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
    /// Or `sight.js` says where something is in a page.
    pub fn script_says(&mut self, news: News) {
        if let News::Seen(seen) = news {
            let tab = self.tab_of(seen.view);
            if let Some((t, tab)) = tab.and_then(|t| Some((t, self.tabs.get_mut(&t)?))) {
                let wants = tab.over.hear(seen.port, seen.what);
                self.carry(t, wants);
            }
            return;
        }
        if news == News::Gone {
            for t in self.tabs.keys().copied().collect::<Vec<_>>() {
                if let Some(tab) = self.tabs.get_mut(&t) {
                    tab.over.leave();
                }
                self.carry(t, vec![Want::Fit]);
            }
        }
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
            News::Said(_) | News::Seen(_) => {}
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
                val("app", tr!("Browser")),
                val("app-id", APP),
                val(
                    "summary",
                    tr!("“{name}” is now installed as an app", name = app.name),
                ),
                val(
                    "body",
                    tr!("To remove it, open it and choose File > Remove App…"),
                ),
            ],
            Err(error) => {
                let error = Err(tr!("The app can’t be installed: {error}", error));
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
                    return self.wonder(
                        t,
                        Ask::Note(tr!("The password service isn’t available").into()),
                    );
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
                format!("{} · {}", tr!("Browser"), value.get("attribution").text()),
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
            let mut props = exchange::player(state, tr!("Browser"), APP);
            self.player = frames::picture(state.get("artwork")).map(|p| self.out.lock().upload(&p));
            props.extend(self.player.as_ref().map(|image| image.prop("image")));
            self.page(|page| page.put("media-player", "player", &props));
        }
        if let Some(old) = old {
            self.out.lock().forget(old);
        }
    }

    // What the desktop says

    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> Vec<Prop> {
        let handled = |is: bool| vec![val("handled", is.to_string())];
        let seat = get(props, "seat").unwrap_or_default().to_owned();
        let seat = seat.as_str();
        let value = get(props, "value").unwrap_or_default();
        if let Some((t, part)) = over::part(id) {
            let Some(tab) = self.tabs.get_mut(&t) else {
                return handled(false);
            };
            let (wants, answer) = tab.over.event(part, kind, props);
            self.carry(t, wants);
            return answer;
        }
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
                let shown = self.front(n).and_then(|t| self.tabs.get(&t));
                let shown = shown.map(draw::shown_address).unwrap_or_default();
                if let Some(window) = self.window(n) {
                    // The field takes another value for a new text, and would lose what was typed.
                    if window.typed.is_none() {
                        window.address = shown;
                    }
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

    // Going back and forward with fingers, see `swipe.rs`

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
        for t in self.tabs.keys().copied().collect::<Vec<_>>() {
            let tab = self.tabs.get_mut(&t);
            let wants = tab.map(|tab| tab.over.wear(&self.look)).unwrap_or_default();
            self.carry(t, wants);
        }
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
            // It may be another language now.
            byo_kit::formats::OBSERVED => self.draw_all(),
            "clipboard" => {
                let own = local(id);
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
        if byo_kit::device::learn_screen(&command) {
            return;
        }
        match command {
            Command::Message {
                kind,
                target,
                props,
                ..
            } if kind.as_str() == "release" => {
                let frame = number(&props, "frame").unwrap_or(0.0) as u64;
                let id = local(&target);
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
                let target = targets.first().map(|t| &**t).unwrap_or_default();
                if self.findable.answer(kind.as_str(), seq, target, &props) {
                    return;
                }
                let target = targets
                    .first()
                    .map(|t| local(t).to_owned())
                    .unwrap_or_default();
                if let ("text-context", Some(("page", t))) = (kind.as_str(), split(&target)) {
                    return self.text_context(t, seq, get(&props, "seat").unwrap_or_default());
                }
                if let ("page-contents", Some(("page", t))) = (kind.as_str(), split(&target)) {
                    return self.page_contents(t, seq, &props);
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
                let id = local(&id).to_owned();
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

    /// What is written on a page, for those that can't see it. The engine answers, see `contents.rs` of `byo-webview`.
    fn page_contents(&mut self, t: u64, seq: u64, props: &[Prop]) {
        let node = get(props, "node").and_then(|n| n.parse().ok());
        let Some(tab) = self.tabs.get_mut(&t).filter(|t| t.view.is_some()) else {
            let error = [val("error", "unhandled")];
            return self
                .out
                .batch(|em| em.response("page-contents", seq, &error));
        };
        tab.readers.push((seq, node));
        for (name, values) in contents::questions(node, has(props, "reveal")) {
            self.view(t, name, values);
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

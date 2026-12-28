//! All `web-view` objects, the engines behind them, and what happens between the two. See `WEBVIEW.md`.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use byo::protocol::RequestKind;
use byo::{Command, Prop};
use byo_kit::component::{self, Installer};
use byo_kit::keys::{KeyStyle, is_shortcut};
use byo_kit::mac_keys;
use byo_kit::out::{Image, SharedOut, base64, clean, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_kit::text_tools::{self, Item as MenuItem};

use crate::asks::Ask;
use crate::bridge::{Badge, News, What};
use crate::downloads::{Downloads, Wish};
use crate::exchange::{self, Item};
use crate::extension::Role;
use crate::fingers::Outcome;
use crate::hub::Engine;
use crate::launch::Launch;
use crate::place::Place;
use crate::theme::Look;
use crate::url::Url;
use crate::view::{Settings, Trouble, View};
use crate::wire::Value;
use crate::words::{Do, Here, Words};
use crate::{address, cards, extension, frames, html, keys, platform, record, theme};

/// How long an engine stays that nobody needs any more
const REST: Duration = Duration::from_secs(20);
/// How long a page that another one has opened waits for a view
const PATIENCE: Duration = Duration::from_secs(10);
/// How large a view is before anyone knows it
const LIKELY: (f64, f64) = (1000.0, 700.0);
/// How large the icon of a page is at most, in pixels
const ICON: u32 = 64;

const MESSAGES: [&str; 23] = [
    "load", "reload", "stop", "back", "forward", "zoom", "find", "undo", "redo", "cut", "copy",
    "paste", "select", "mute", "download", "close", "focus", "forget", "again", "previous", "next",
    "find-end", "launch",
];

/// What an address given by an app can begin with. Files aren't among them, as an app may not be allowed to read those.
const SCHEMES: [&str; 4] = ["http:", "https:", "about:", "data:"];

pub type Boxed = Box<dyn Engine + Send>;

/// An engine that runs now
pub struct Started {
    pub engine: Boxed,
    /// Where it stores what isn't kept
    pub temporary: Option<PathBuf>,
}

/// What starts one for a place, and has [`WebViews::started`] called with that number then. If there is a thread, it
/// ends the one before that had the same folder, which has to be done first.
pub type Start = Box<dyn FnMut(u64, &Place, &Look, &Role, Option<JoinHandle<()>>)>;

struct Hub {
    /// Stays the same if it has to be started again
    number: u64,
    /// Which time that is
    run: u64,
    place: Place,
    engine: Option<Boxed>,
    temporary: Option<PathBuf>,
    crashes: Vec<Instant>,
    trouble: Option<Trouble>,
    downloads: Downloads,
    app: (String, String),
    window: Option<String>,
    player: Option<Image>,
    notes: HashSet<u64>,
    unused: Option<Instant>,
}

impl Hub {
    fn tell(&self, name: &str, values: Value) {
        if let Some(engine) = &self.engine {
            engine.send(name, values);
        }
    }

    fn id(&self, name: &str) -> String {
        format!("h{}-{name}", self.number)
    }
}

/// A page that another one has opened, and that has no view yet
struct Opened {
    hub: u64,
    view: u64,
    state: Value,
    since: Instant,
    /// What the engine has said about it until now
    said: Vec<(String, Value)>,
}

/// What an answer is for, with the number of the engine and that of its request
enum Asked {
    Text(u64, u64),
    /// What a page wants to know about all that is copied: what there is still to ask for, and what was found
    Item {
        hub: u64,
        request: u64,
        owner: String,
        left: Vec<&'static str>,
        kind: &'static str,
        found: Vec<Value>,
    },
    Opened(Option<(u64, u64)>),
    /// What the writing tools have made, with the number that [`Words`] knows
    Write(u64),
}

struct Copy {
    id: String,
    seat: String,
    items: Vec<Item>,
    is_primary: bool,
}

/// What others have copied
struct Others {
    id: String,
    types: Vec<String>,
    is_primary: bool,
}

/// Where a view was before a crash of ours
struct Before {
    state: String,
    given: String,
    url: String,
}

pub struct WebViews {
    pub out: SharedOut,
    client: String,
    start: Start,
    /// Downloads the engine
    pub installer: Installer,
    data: PathBuf,
    hubs: Vec<Hub>,
    ending: Vec<(Place, JoinHandle<()>)>,
    pub views: HashMap<u64, View>,
    opened: HashMap<u64, Opened>,
    before: HashMap<String, Before>,
    next: u64,
    /// The numbers of the next events, by their kind
    sequences: HashMap<String, u64>,
    look: Look,
    /// What pages look like now
    worn: Look,
    keys: KeyStyle,
    opener: Option<String>,
    /// Keys that a page has now, which are for the app if it doesn't want them
    pressed: HashMap<u64, (u64, Vec<Prop>)>,
    /// What each key was when it was pressed
    replaced: HashMap<String, Vec<Prop>>,
    asked: HashMap<u64, Asked>,
    copies: Vec<Copy>,
    others: Vec<Others>,
    /// Dialogs for where to save something: which engine, and which of its requests
    saving: HashMap<u64, (u64, u64)>,
    /// Looking up what is in pages, reading it aloud and so on
    words: Words,
    /// What to search the web with
    search: String,
}

/// What the browser searches with, which is a setting of it, too
const SEARCH: &str = "wish-search";

/// The object for whether pages should look like the desktop, which is a setting of the browser
const WISH: &str = "wish-look";

/// `page-3` is `page` for the view 3.
fn split(id: &str) -> Option<(&str, u64)> {
    let (name, number) = id.rsplit_once('-')?;
    Some((name, number.parse().ok()?))
}

/// `h2-load-3` is `load-3` for the engine 2.
fn of_hub(id: &str) -> Option<(u64, &str)> {
    let (number, name) = id.strip_prefix('h')?.split_once('-')?;
    Some((number.parse().ok()?, name))
}

fn is_allowed(url: &str) -> bool {
    let is = |scheme: &&str| {
        url.get(..scheme.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(scheme))
    };
    SCHEMES.iter().any(is)
}

fn handled(is: bool) -> Vec<Prop> {
    vec![val("handled", is.to_string())]
}

impl WebViews {
    /// `client` is what we are called, and `data` where the folders of all apps are.
    pub fn new(out: SharedOut, client: String, data: PathBuf, start: Start) -> Self {
        out.batch(|em| {
            em.claim("web-view")?;
            em.observe_many(&[
                "appearance",
                "theme",
                "skin",
                "key-bindings",
                "clipboard",
                "opener",
            ])?;
            let wish = [
                val("domain", "browser"),
                val("key", "page-controls"),
                val("default", "theme"),
            ];
            em.upsert("setting", WISH, &wish)?;
            let search = [
                val("domain", "browser"),
                val("key", "search"),
                val("default", address::ENGINES[0].0),
            ];
            em.upsert("setting", SEARCH, &search)?;
            let messages = MESSAGES.map(|name| format!("web-view?{name}"));
            em.handle_many(&messages.each_ref().map(String::as_str))
        });
        let words = Words::new(out.clone(), client.clone());
        Self {
            out,
            client,
            start,
            installer: Installer::new(&crate::hub::COMPONENT, "byo-webview"),
            data,
            hubs: Vec::new(),
            ending: Vec::new(),
            views: HashMap::new(),
            opened: HashMap::new(),
            before: HashMap::new(),
            next: 0,
            sequences: HashMap::new(),
            look: Look::default(),
            worn: Look::default(),
            keys: KeyStyle::default(),
            opener: None,
            pressed: HashMap::new(),
            replaced: HashMap::new(),
            asked: HashMap::new(),
            copies: Vec::new(),
            others: Vec::new(),
            saving: HashMap::new(),
            words,
            search: address::ENGINES[0].0.into(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// An event for the app, whether it has asked for it or not
    fn tell_app(&mut self, n: u64, kind: &str, props: &[Prop]) {
        let Some(id) = self.views.get(&n).map(|v| v.id.clone()) else {
            return;
        };
        let next = self.sequences.entry(kind.to_owned()).or_default();
        let seq = *next;
        *next += 1;
        self.out.batch(|em| em.event(kind, seq, &id, props));
    }

    /// The same only if it has. Returns whether that is so.
    fn offer(&mut self, n: u64, kind: &str, props: &[Prop]) -> bool {
        let wants = self.views.get(&n).is_some_and(|v| v.settings.wants(kind));
        if wants {
            self.tell_app(n, kind, props);
        }
        wants
    }

    /// Show what is different, and tell the app about it.
    fn settle(&mut self, n: u64) {
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        let mut page = Page::new(());
        view.update(&mut page);
        let news = view.news();
        page.send(&self.out);
        if let Some(props) = news {
            self.tell_app(n, "state", &props);
        }
        self.tell_bar(n);
        self.tell_actions(n);
    }

    /// Whoever has the menus gets to know what can be done with a page that has the focus.
    fn tell_actions(&mut self, n: u64) {
        let seat = self.views.get(&n).and_then(|v| v.seat.clone());
        let Some(here) = seat.and_then(|seat| self.here(n, &seat)) else {
            return;
        };
        let standards = self.words.standards(&here);
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        let props = view.actions(&here.seat, standards);
        if view.said_actions != props {
            view.said_actions.clone_from(&props);
            self.page(|page| page.put("app-actions", &format!("edit-{n}"), &props));
        }
    }

    /// The same for all of them, as there is something else for texts now
    fn tell_all_actions(&mut self) {
        for n in self.views.keys().copied().collect::<Vec<_>>() {
            self.tell_actions(n);
        }
    }

    // What can be done with the text of a page, see `words.rs`

    fn here(&self, n: u64, seat: &str) -> Option<Here> {
        let view = self.views.get(&n)?;
        Some(Here {
            t: n,
            seat: seat.to_owned(),
            window: view.settings.window.clone(),
            can_change: view.takes_text() && !view.settings.is_untrusted,
            is_private: view.settings.is_private,
            ime: view.ime.clone(),
        })
    }

    fn carry_out(&mut self, n: u64, all: Vec<Do>, seat: &str) {
        for one in all {
            match one {
                Do::Page(name, values) => self.view(n, name, values),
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

    /// Something of a menu that is about the text. Returns whether it is known.
    fn choose_words(&mut self, n: u64, name: &str, seat: &str, is_context: bool) -> bool {
        let Some(here) = self.here(n, seat) else {
            return false;
        };
        let all = self.words.chosen(&here, name, is_context);
        let is_known = all.is_some();
        self.carry_out(n, all.unwrap_or_default(), seat);
        is_known
    }

    /// The page of an installed app gets to know what of it is below the buttons of its window.
    fn tell_bar(&mut self, n: u64) {
        let news = self.views.get_mut(&n).and_then(View::bar_news);
        let engine = self.hub_of(n).and_then(|h| h.engine.as_ref());
        if let Some(((port, message), engine)) = news.zip(engine) {
            engine.tell_page(port, &message);
        }
    }

    // Engines

    fn hub(&self, number: u64) -> Option<&Hub> {
        self.hubs.iter().find(|h| h.number == number)
    }

    fn hub_mut(&mut self, number: u64) -> Option<&mut Hub> {
        self.hubs.iter_mut().find(|h| h.number == number)
    }

    fn hub_of(&self, n: u64) -> Option<&Hub> {
        let place = &self.views.get(&n)?.place;
        self.hubs.iter().find(|h| h.place == *place)
    }

    fn tell(&self, hub: u64, name: &str, values: Value) {
        if let Some(hub) = self.hub(hub) {
            hub.tell(name, values);
        }
    }

    /// Something for the page of a view
    fn view(&self, n: u64, name: &str, values: Value) {
        let page = self.views.get(&n).and_then(|v| v.view);
        if let (Some(page), Some(hub), Value::Record(mut fields)) = (page, self.hub_of(n), values) {
            fields.push(("view_id".into(), page.into()));
            hub.tell(name, Value::Record(fields));
        }
    }

    fn view_of(&self, hub: u64, page: u64) -> Option<u64> {
        let place = &self.hub(hub)?.place;
        let mut all = self.views.values();
        all.find(|v| v.view == Some(page) && v.place == *place)
            .map(|v| v.n)
    }

    fn views_of(&self, place: &Place) -> Vec<u64> {
        let all = self.views.values().filter(|v| v.place == *place);
        let mut all: Vec<u64> = all.map(|v| v.n).collect();
        all.sort_unstable();
        all
    }

    /// Have an engine for a view, and its page in that once it is there.
    fn enter(&mut self, n: u64) {
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        view.trouble = None;
        let (place, settings) = (view.place.clone(), &view.settings);
        let name = match settings.app.as_str() {
            "" => "Website",
            name => name,
        };
        let app = (name.to_owned(), settings.app_id.clone());
        let window = settings.window.clone();
        if let Some(hub) = self.hubs.iter_mut().find(|h| h.place == place) {
            hub.unused = None;
            match (&hub.trouble, &hub.engine) {
                (Some(trouble), _) => {
                    let trouble = trouble.clone();
                    if let Some(view) = self.views.get_mut(&n) {
                        view.trouble = Some(trouble);
                    }
                }
                (None, Some(_)) => self.create(n),
                (None, None) => {}
            }
            return;
        }
        let number = self.id();
        self.hubs.push(Hub {
            number,
            run: 0,
            place,
            engine: None,
            temporary: None,
            crashes: Vec::new(),
            trouble: None,
            downloads: Downloads::new(&format!("h{number}-"), &app.0, &app.1),
            app,
            window,
            player: None,
            notes: HashSet::new(),
            unused: None,
        });
        self.run(number);
        let trouble = self.hub(number).and_then(|h| h.trouble.clone());
        if let Some(view) = self.views.get_mut(&n) {
            view.trouble = trouble;
        }
    }

    fn run(&mut self, number: u64) {
        let run = self.id();
        let Some(at) = self.hubs.iter().position(|h| h.number == number) else {
            return;
        };
        let hub = &mut self.hubs[at];
        (hub.run, hub.trouble) = (run, None);
        if self.installer.is_running() {
            hub.trouble = Some(Trouble::Missing(self.installer.shown()));
            return;
        }
        let ending = self.ending.iter().position(|(p, _)| *p == hub.place);
        let ending = ending.map(|at| self.ending.swap_remove(at).1);
        // All pages of an app share an engine, so the first view decides.
        let mut views: Vec<&View> = self.views.values().collect();
        views.retain(|v| v.place == hub.place);
        let first = views.iter().min_by_key(|v| v.n);
        let role = first.map(|v| v.settings.role()).unwrap_or_default();
        // Documents are black on white, whatever everything else is.
        let look = match hub.place.is_document() {
            true => Look {
                is_dark: false,
                ..self.look.clone()
            },
            false => self.look.clone(),
        };
        (self.start)(run, &hub.place, &look, &role, ending);
    }

    /// An engine runs now, or not. An empty error is that it isn't installed.
    pub fn started(&mut self, run: u64, result: Result<Started, String>) {
        let Some(at) = self.hubs.iter().position(|h| h.run == run) else {
            // Nobody needs it any more.
            if let Ok(started) = result {
                finish(started.engine, started.temporary);
            }
            return;
        };
        let hub = &mut self.hubs[at];
        let place = hub.place.clone();
        match result {
            Ok(started) => {
                let engine = &started.engine;
                engine.send("ui_did_start", record! {});
                engine.send("set_blocks_pop_ups", record! { blocks: true });
                engine.send(
                    "set_scripting_enabled",
                    record! { enabled: !place.is_document() },
                );
                // It may be different since the engine was started.
                engine.set_sheet(&self.look.sheet());
                (hub.engine, hub.temporary) = (Some(started.engine), started.temporary);
                hub.trouble = None;
                for n in self.views_of(&place) {
                    self.create(n);
                    self.settle(n);
                }
                self.show_look();
            }
            Err(error) => {
                if !error.is_empty() {
                    tracing::error!("{error}");
                }
                hub.trouble = Some(match error.is_empty() {
                    true => Trouble::Missing(self.installer.shown()),
                    false => Trouble::Failed(error),
                });
                self.show_trouble(at);
            }
        }
    }

    fn show_trouble(&mut self, at: usize) {
        let (place, trouble) = (self.hubs[at].place.clone(), self.hubs[at].trouble.clone());
        for n in self.views_of(&place) {
            if let Some(view) = self.views.get_mut(&n) {
                view.trouble.clone_from(&trouble);
            }
            self.settle(n);
        }
    }

    /// An engine has ended, which shouldn't happen. Everything is loaded again, unless that is why.
    pub fn lost(&mut self, run: u64) {
        let Some(at) = self.hubs.iter().position(|h| h.run == run) else {
            return;
        };
        let hub = &mut self.hubs[at];
        let now = Instant::now();
        hub.crashes
            .retain(|c| now.duration_since(*c) < Duration::from_secs(60));
        hub.crashes.push(now);
        let mut page = Page::new(());
        hub.downloads.clear(&mut page);
        if hub.player.is_some() {
            page.remove("media-player", &hub.id("player"));
        }
        for note in std::mem::take(&mut hub.notes) {
            page.remove("notification", &hub.id(&format!("note-{note}")));
        }
        let has_crashed_often = hub.crashes.len() > 2;
        let (number, place) = (hub.number, hub.place.clone());
        self.words.forget_hub(number);
        let hub = &mut self.hubs[at];
        let (player, engine) = (hub.player.take(), hub.engine.take());
        let temporary = hub.temporary.take();
        page.send(&self.out);
        if let Some(player) = player {
            self.out.lock().forget(player);
        }
        if let Some(engine) = engine {
            self.ending.push((place.clone(), finish(engine, temporary)));
        }
        self.opened.retain(|_, opened| opened.hub != number);
        for n in self.views_of(&place) {
            self.forget_page(n);
        }
        if has_crashed_often {
            let text = "The browser engine crashed several times.";
            self.hubs[at].trouble = Some(Trouble::Failed(text.into()));
            self.show_trouble(at);
        } else {
            self.run(number);
            self.views_of(&place)
                .into_iter()
                .for_each(|n| self.settle(n));
        }
    }

    /// The page of a view is gone. The last picture of it stays.
    fn forget_page(&mut self, n: u64) {
        self.words.forget(n);
        self.pressed.retain(|_, (of, _)| *of != n);
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        view.view = None;
        view.port = None;
        view.is_loading = false;
        (view.is_awake, view.is_audible) = (false, false);
        view.asks.clear();
        view.typed.clear();
        view.about = None;
        let had_menu = view.picking.take().is_some();
        self.page(|page| {
            if had_menu {
                page.remove("popup", &format!("pick-{n}"));
            }
        });
    }

    /// Try everything again that didn't work.
    fn again(&mut self) {
        let numbers: Vec<u64> = self
            .hubs
            .iter()
            .filter(|h| h.trouble.is_some())
            .map(|h| h.number)
            .collect();
        for number in numbers {
            let Some(hub) = self.hub_mut(number) else {
                continue;
            };
            hub.crashes.clear();
            self.run(number);
            if let Some(at) = self.hubs.iter().position(|h| h.number == number) {
                self.show_trouble(at);
            }
        }
    }

    /// Something happens with the download of the engine.
    fn installer_changed(&mut self) {
        let shown = self.installer.shown();
        for at in 0..self.hubs.len() {
            if matches!(self.hubs[at].trouble, Some(Trouble::Missing(_))) {
                self.hubs[at].trouble = Some(Trouble::Missing(shown.clone()));
                self.show_trouble(at);
            }
        }
    }

    pub fn component_says(&mut self, news: component::News) {
        match self.installer.hear(news, &self.out) {
            component::Heard::Nothing => {}
            component::Heard::Changed => self.installer_changed(),
            component::Heard::Installed => self.again(),
        }
    }

    /// End an engine, and with it what is still in its views.
    fn end(&mut self, number: u64) {
        let Some(at) = self.hubs.iter().position(|h| h.number == number) else {
            return;
        };
        self.words.forget_hub(number);
        let mut hub = self.hubs.remove(at);
        let mut page = Page::new(());
        hub.downloads.clear(&mut page);
        if hub.player.is_some() {
            page.remove("media-player", &hub.id("player"));
        }
        for note in &hub.notes {
            page.remove("notification", &hub.id(&format!("note-{note}")));
        }
        page.send(&self.out);
        if let Some(player) = hub.player.take() {
            self.out.lock().forget(player);
        }
        if let Some(engine) = hub.engine.take() {
            let thread = finish(engine, hub.temporary.take());
            self.ending.push((hub.place, thread));
        }
    }

    /// From time to time. Returns when to come back.
    pub fn tick(&mut self) -> Duration {
        self.wear();
        self.ending.retain(|(_, thread)| !thread.is_finished());
        let now = Instant::now();
        let late: Vec<u64> = self
            .opened
            .iter()
            .filter(|(_, o)| now.duration_since(o.since) > PATIENCE)
            .map(|(id, _)| *id)
            .collect();
        for id in late {
            if let Some(opened) = self.opened.remove(&id) {
                self.tell(opened.hub, "destroy_view", record! { view_id: opened.view });
            }
        }
        for view in self.views.values_mut() {
            view.launch.take_if(|launch| launch.is_late(now));
        }
        let used: HashSet<&Place> = self.views.values().map(|v| &v.place).collect();
        let mut done = Vec::new();
        for hub in &mut self.hubs {
            hub.downloads.is_seen = used.contains(&hub.place);
            let is_used = used.contains(&hub.place) || hub.downloads.are_needed()
                // One that is starting has to have ended before there is another one with its folder.
                || hub.engine.is_none() && hub.trouble.is_none();
            hub.unused = match is_used {
                true => None,
                false => hub.unused.or(Some(now)),
            };
            if hub
                .unused
                .is_some_and(|since| now.duration_since(since) >= REST)
            {
                done.push(hub.number);
            }
        }
        done.into_iter().for_each(|number| self.end(number));
        let is_waiting = !self.opened.is_empty() || self.hubs.iter().any(|h| h.unused.is_some());
        Duration::from_secs(if is_waiting { 2 } else { 60 })
    }

    /// All engines end, and write down what they have to.
    pub fn quit(&mut self) {
        for number in self.hubs.iter().map(|h| h.number).collect::<Vec<_>>() {
            self.end(number);
        }
        for (_, thread) in self.ending.drain(..) {
            let _ = thread.join();
        }
    }

    // Pages

    /// A page of the engine for a view, with what the app wants to have in it
    fn create(&mut self, n: u64) {
        let Some(view) = self.views.get(&n).filter(|v| v.view.is_none()) else {
            return;
        };
        let look = Look {
            is_dark: self.look.is_dark && !view.place.is_document(),
            ..self.look.clone()
        };
        let request = record! {
            is_private: if view.place.keeps() { "No" } else { "Yes" },
            device_pixel_ratio: view.ratio,
            maximum_frames_per_second: 60.0,
            system_theme: theme::theme(&look),
            is_tab: true,
        };
        let engine = self.hub_of(n).and_then(|h| h.engine.as_ref());
        let answer = engine.and_then(|e| e.ask("create_view", record! { request: request }));
        let Some(answer) = answer else {
            return;
        };
        self.adopt(n, answer.get("view_id").id());
        self.load(n);
    }

    fn adopt(&mut self, n: u64, page: u64) {
        if let Some(view) = self.views.get_mut(&n) {
            view.view = Some(page);
        }
        self.view(
            n,
            "view_set_presents_from_cpu_memory",
            record! { presents_from_cpu_memory: true },
        );
        self.fit(n);
        self.see(n);
    }

    fn fit(&self, n: u64) {
        let Some(view) = self.views.get(&n) else {
            return;
        };
        // It isn't laid out yet, but scripts already ask how large the page is, and then decide for how much space it is.
        let space = match view.space {
            (0.0, 0.0) => LIKELY,
            space => space,
        };
        let side = |side: f64| (side * view.ratio).round() as i32;
        let (width, height) = (side(space.0), side(space.1));
        if width > 0 && height > 0 {
            let size = record! { width: width, height: height };
            let values = record! { size: size, device_pixel_ratio: view.ratio };
            self.view(n, "view_set_viewport", values);
        }
    }

    /// Tell the page whether anyone can see it.
    fn see(&self, n: u64) {
        let is_seen = self.views.get(&n).is_some_and(|v| !v.settings.is_hidden);
        self.view(
            n,
            "view_set_current_tab_of_window",
            record! { current_tab_of_window: is_seen },
        );
        let state = if is_seen { "visible" } else { "hidden" };
        self.view(
            n,
            "view_set_system_visibility_state",
            record! { visibility_state: state },
        );
    }

    /// What the app has said that should be there
    fn load(&mut self, n: u64) {
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        if view.view.is_none() {
            // It comes back here once there is an engine.
            return self.enter(n);
        }
        view.refused.clear();
        match &view.settings.html {
            Some(text) if view.settings.is_untrusted => {
                let clean = html::clean(text, view.settings.has_remote);
                let page = Value::Bytes(clean.html.into_bytes());
                self.view(n, "view_load_html", record! { html: page });
                if clean.blocked > 0 {
                    let props = [val("pictures", clean.blocked.to_string())];
                    self.offer(n, "blocked", &props);
                }
            }
            Some(text) => {
                let page = Value::Bytes(text.clone().into_bytes());
                self.view(n, "view_load_html", record! { html: page });
            }
            None => {
                // After a crash of the engine, or ours, it goes on where it was.
                let url = view.url.clone();
                self.go(n, &url);
            }
        }
    }

    fn go(&mut self, n: u64, url: &str) {
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        // Whatever is in a document of someone else, it has no address.
        if view.settings.is_untrusted || !is_allowed(url) {
            if !url.is_empty() {
                view.trouble = Some(Trouble::Failed("This address can’t be opened here.".into()));
            }
            return;
        }
        view.trouble = None;
        if view.view.is_none() {
            // It is loaded once there is an engine.
            url.clone_into(&mut view.url);
            return self.enter(n);
        }
        self.view(
            n,
            "view_load",
            record! { url: Some(url), history_behavior: "auto" },
        );
    }

    fn expand(&mut self, seq: u64, id: String, props: &[Prop]) {
        let client = id.split(':').next().unwrap_or_default();
        let settings = Settings::parse(client, props);
        let known = self.views.values().find(|v| v.id == id).map(|v| v.n);
        let n = match known {
            Some(n) => {
                self.change(n, settings);
                n
            }
            None => self.add(id, settings),
        };
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        view.fingers.is_phone = byo_kit::device::says_phone(props);
        let mut page = Page::new(());
        view.expand(&mut page);
        self.out
            .batch(|em| em.expanded_with(seq, |em| em.raw(&page.commands)));
        self.settle(n);
    }

    fn add(&mut self, id: String, settings: Settings) -> u64 {
        let n = self.id();
        let mut view = View::new(n, id.clone(), settings);
        if let Some(before) = self.before.remove(&id) {
            if before.given == view.settings.url && view.place.keeps() {
                view.url = before.url;
            }
            self.out.batch(|em| em.destroy("state", &before.state));
        }
        let page = view.settings.page.and_then(|page| {
            // Only an app whose page has opened it gets it.
            let hub = self.opened.get(&page).and_then(|o| self.hub(o.hub));
            hub.filter(|h| h.place == view.place)?;
            self.opened.remove(&page)
        });
        self.views.insert(n, view);
        let Some(page) = page else {
            self.enter(n);
            return n;
        };
        if let Some(view) = self.views.get_mut(&n) {
            view.learn(&page.state);
        }
        self.adopt(n, page.view);
        for (name, value) in page.said {
            self.page_says(n, &name, &value);
        }
        n
    }

    /// The app wants something else.
    fn change(&mut self, n: u64, new: Settings) {
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        let old = std::mem::replace(&mut view.settings, new.clone());
        let place = new.place(&view.client);
        let is_other = (&old.url, &old.html) != (&new.url, &new.html);
        if is_other {
            view.url.clone_from(&new.url);
        }
        if place != view.place {
            self.leave(n);
            if let Some(view) = self.views.get_mut(&n) {
                view.place = place;
            }
            self.enter(n);
            return;
        }
        if is_other {
            match new.html {
                Some(_) => self.load(n),
                None => self.go(n, &new.url),
            }
        }
        if old.is_hidden != new.is_hidden {
            self.see(n);
        }
        if old.is_full != new.is_full {
            let is_full = if new.is_full { "Yes" } else { "No" };
            self.view(
                n,
                "view_set_is_fullscreen",
                record! { is_fullscreen: is_full },
            );
            if !new.is_full {
                self.view(n, "view_exit_fullscreen", record! {});
            }
        }
    }

    /// Nothing of the page stays.
    fn leave(&mut self, n: u64) {
        let page = self.views.get(&n).and_then(|v| v.view);
        if let (Some(page), Some(hub)) = (page, self.hub_of(n)) {
            hub.tell("destroy_view", record! { view_id: page });
        }
        self.forget_page(n);
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        let (had_picture, had_cursor) = (view.has_picture, view.drawn_cursor.take().is_some());
        let pixels = view.pixels();
        view.has_picture = false;
        view.frames = frames::Frames::default();
        view.generation += 1;
        view.cursor = "default".into();
        self.page(|page| {
            if had_picture {
                page.remove("buffer", &pixels);
            }
            if had_cursor {
                page.remove("buffer", &format!("pointer-{n}"));
            }
        });
    }

    fn drop_view(&mut self, id: &str) {
        let Some(n) = self.views.values().find(|v| v.id == id).map(|v| v.n) else {
            return;
        };
        let has_menu = self.views[&n].about.is_some();
        self.release_navigations(n);
        self.leave(n);
        self.words.close(n);
        let view = self.views.remove(&n);
        let has_focus = view.as_ref().is_some_and(|v| v.seat.is_some());
        let has_dialog = view.is_some_and(|v| v.has_dialog);
        self.page(|page| {
            if has_focus {
                page.remove("app-actions", &format!("edit-{n}"));
            }
            page.remove("state", &format!("at-{n}"));
            if has_menu {
                page.remove("popup", &format!("context-{n}"));
            }
            if has_dialog {
                page.remove("file-dialog", &format!("files-{n}"));
            }
        });
    }

    /// Have the orchestrator keep where it is, in case we crash.
    fn keep(&self, n: u64) {
        let Some(view) = self.views.get(&n) else {
            return;
        };
        if view.place.keeps() && view.settings.html.is_none() {
            let props = [
                val("for", &*view.id),
                val("given", &*view.settings.url),
                val("url", &*view.url),
            ];
            self.page(|page| page.put("state", &format!("at-{n}"), &props));
        }
    }

    // What apps say

    fn message(&mut self, kind: &str, id: &str, props: &[Prop]) {
        let Some(view) = self.views.values().find(|v| v.id == id) else {
            return;
        };
        let (n, seat) = (view.n, get(props, "seat").unwrap_or_default());
        let bypass = if has(props, "all") { "Yes" } else { "No" };
        let (message, values) = match kind {
            "load" => {
                let url = get(props, "url").unwrap_or_default().to_owned();
                self.go(n, &url);
                return self.settle(n);
            }
            "reload" if view.settings.html.is_some() => return self.load(n),
            "reload" => ("view_reload", record! { bypass_cache: bypass }),
            "stop" => ("view_stop_loading", record! {}),
            // A document has only one page.
            "back" | "forward" if view.settings.is_untrusted => return,
            "back" => ("view_traverse_the_history_by_delta", record! { delta: -1 }),
            "forward" => ("view_traverse_the_history_by_delta", record! { delta: 1 }),
            "zoom" => match get(props, "by") {
                Some("in") => ("view_zoom_in", record! {}),
                Some("out") => ("view_zoom_out", record! {}),
                _ => ("view_reset_zoom", record! {}),
            },
            "find" => {
                let text = get(props, "text").unwrap_or_default();
                let case = match text.chars().any(char::is_uppercase) {
                    true => "CaseSensitive",
                    false => "CaseInsensitive",
                };
                (
                    "view_find_in_page",
                    record! { query: text, case_sensitivity: case },
                )
            }
            "next" => ("view_find_in_page_next_match", record! {}),
            "previous" => ("view_find_in_page_previous_match", record! {}),
            "find-end" => ("view_find_in_page_end", record! {}),
            "undo" => ("view_undo", record! {}),
            "redo" => ("view_redo", record! {}),
            "cut" => ("view_cut_selection", record! {}),
            "copy" => ("view_copy_selection", record! {}),
            "paste" => {
                let mode = if has(props, "plain") {
                    "PlainTextOnly"
                } else {
                    "AllMimeTypes"
                };
                ("view_paste", record! { paste_mode: mode })
            }
            "select" => ("view_select_all", record! {}),
            "mute" => ("view_toggle_page_mute_state", record! {}),
            "download" if !view.settings.is_untrusted => {
                let url = get(props, "url").unwrap_or_default();
                if !is_allowed(url) {
                    return;
                }
                (
                    "view_download_url",
                    record! { url: url, prompt_for_path: true },
                )
            }
            // It is asked first, as someone may have typed something there. `!close` says that it is fine.
            "close" => match view.view {
                Some(_) => ("view_request_close", record! {}),
                None => return self.tell_app(n, "close", &[]),
            },
            "focus" => {
                let seat = seat.to_owned();
                return self.focus(n, &seat);
            }
            "again" => return self.again(),
            _ => return,
        };
        self.view(n, message, values);
    }

    fn focus(&self, n: u64, seat: &str) {
        let Some(view) = self.views.get(&n) else {
            return;
        };
        let id = match view.asks.front() {
            Some(ask) if !ask.fields().is_empty() => format!("field-0-{n}"),
            Some(_) => format!("card-{n}"),
            None => format!("page-{n}"),
        };
        self.page(|page| page.focus(&id, seat));
    }

    /// Everything that the pages of this app have stored goes away. Its views are empty then, until it loads something, as
    /// this is for apps that are being removed, too.
    fn forget(&mut self, id: &str) -> Vec<Prop> {
        let client = id.split(':').next().unwrap_or_default().to_owned();
        let place = Place::Own(client);
        let views = self.views_of(&place);
        let mut hubs = self.hubs.iter().filter(|h| h.place == place);
        if views.is_empty() || hubs.any(|h| h.engine.is_none() && h.trouble.is_none()) {
            return vec![val("error", "busy")];
        }
        views.iter().for_each(|n| self.leave(*n));
        let hub = self.hubs.iter().find(|h| h.place == place);
        if let Some(number) = hub.map(|h| h.number) {
            self.end(number);
        }
        // It writes there until it has ended.
        if let Some(at) = self.ending.iter().position(|(p, _)| *p == place) {
            let _ = self.ending.swap_remove(at).1.join();
        }
        let folder = place.folder(&self.data);
        let result = folder.map_or(Ok(()), |f| match std::fs::remove_dir_all(f) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            result => result,
        });
        for n in views {
            self.page(|page| page.remove("state", &format!("at-{n}")));
            if let Some(view) = self.views.get_mut(&n) {
                view.url.clear();
            }
            self.settle(n);
        }
        match result {
            Ok(()) => Vec::new(),
            Err(error) => vec![val("error", error.to_string())],
        }
    }

    // What installed apps can do, see `bridge.rs`

    /// Something for the page at an address of an app, which is loaded for that if it isn't there.
    pub fn launch(&mut self, id: &str, props: &[Prop]) -> Vec<Prop> {
        let view = self.views.values_mut().find(|v| v.id == id);
        let app = view.and_then(|v| Some((v.settings.app_scope.clone()?, v)));
        let Some((scope, view)) = app else {
            return vec![val("error", "unhandled")];
        };
        let mut launch = match Launch::parse(props, &scope, Instant::now()) {
            Ok(launch) => launch,
            Err(error) => return vec![val("error", error)],
        };
        let is_there = launch.is_for(&view.url) && view.is_of_app(&view.url);
        if is_there && let Some(port) = view.port {
            self.give(id, port, &launch);
            return Vec::new();
        }
        let (n, url) = (view.n, launch.url().to_string());
        launch.wait(!is_there && (view.is_loading || view.port.is_none()));
        view.launch = Some(launch);
        // Otherwise it is on its way.
        if !is_there {
            self.go(n, &url);
            self.settle(n);
        }
        Vec::new()
    }

    fn give(&self, id: &str, port: u64, launch: &Launch) {
        let view = self.views.values().find(|v| v.id == id);
        let hub = view.and_then(|v| self.hub_of(v.n));
        if let Some(engine) = hub.and_then(|h| h.engine.as_ref()) {
            let messages = launch.messages();
            messages.iter().for_each(|m| engine.tell_page(port, m));
        }
    }

    /// A script of ours in a page says something, or it is about all of them.
    pub fn script_says(&mut self, run: u64, news: News) {
        let Some(hub) = self.hubs.iter().find(|h| h.run == run) else {
            return;
        };
        let (number, place) = (hub.number, hub.place.clone());
        let said = match news {
            News::Said(said) => said,
            News::Gone => {
                let views = self.views.values_mut().filter(|v| v.place == place);
                views.for_each(|v| (v.port, v.places) = (None, None));
                return;
            }
        };
        let Some(n) = self.view_of(number, said.view) else {
            return;
        };
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        if said.what == What::Closed {
            if view.port.take_if(|port| *port == said.port).is_some() {
                view.places = None;
            }
            return;
        }
        // The engine only runs our scripts there, but this is what counts.
        if !view.is_of_app(&said.url) {
            return;
        }
        if view.port.replace(said.port) != Some(said.port) {
            // It is another page.
            view.places = None;
        }
        match said.what {
            What::Opened => {
                let launch = view.launch.take_if(|l| l.meets(&said.url));
                let id = view.id.clone();
                if let Some(launch) = launch {
                    self.give(&id, said.port, &launch);
                }
                self.tell_bar(n);
            }
            What::Drag(places) => view.places = Some(places),
            What::Badge(badge) => {
                let props = match badge {
                    Badge::None => Vec::new(),
                    Badge::Dot => vec![flag("dot")],
                    Badge::Count(count) => vec![val("count", count.to_string())],
                };
                self.offer(n, "badge", &props);
            }
            // That is only for the browser.
            What::Install | What::Closed => {}
        }
    }

    pub fn command(&mut self, command: Command) {
        match command {
            Command::Request {
                kind: RequestKind::Expand,
                seq,
                targets,
                props,
            } => {
                let id = targets.first().map(|t| t.to_string()).unwrap_or_default();
                self.expand(seq, id, &props);
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map(|t| t.to_string()).unwrap_or_default();
                let own = target.rsplit(':').next().unwrap_or_default();
                if let ("text-context", Some(("page", n))) = (kind.as_str(), split(own)) {
                    return self.text_context(n, seq, get(&props, "seat").unwrap_or_default());
                }
                let answer = match (kind.as_str(), split(own)) {
                    ("forget", _) => self.forget(&target),
                    ("launch", _) => self.launch(&target, &props),
                    ("paste", _) => match self.copies.iter().find(|c| c.id == own) {
                        Some(copy) => exchange::paste(&copy.items, &props),
                        None => vec![val("error", "failed")],
                    },
                    _ => vec![val("error", "unhandled")],
                };
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Response { seq, props, .. } => {
                if let Some(asked) = self.asked.remove(&seq) {
                    self.answered(asked, &props);
                }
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
                if let Some((_, n)) = split(&id) {
                    self.settle(n);
                }
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } => match kind.as_str() {
                "release" => self.release(&target, &props),
                kind => self.message(kind, &target, &props),
            },
            Command::Upsert { kind, id, props } => self.observed(&kind, &id, &props, true),
            Command::Patch { kind, id, props } => self.observed(&kind, &id, &props, false),
            Command::Destroy { kind, id } => match &*kind {
                "skin" => self.look.theme.forget(&kind, &id),
                "appearance" | "theme" => {}
                "clipboard" => self.others.retain(|o| *o.id != *id),
                "opener" => self.opener = None,
                _ if self.words.forget_tool(&kind, &id) => self.tell_all_actions(),
                _ => self.drop_view(&id),
            },
            _ => {}
        }
    }

    /// The compositor has read a picture.
    fn release(&mut self, target: &str, props: &[Prop]) {
        let frame = number(props, "frame").unwrap_or(0.0) as u64;
        let id = target.rsplit(':').next().unwrap_or_default();
        let view = split(id).and_then(|(_, n)| self.views.get_mut(&n));
        // It may be one of an engine before.
        let Some(view) = view.filter(|v| v.pixels() == id) else {
            return;
        };
        let (n, back) = (view.n, view.frames.released(frame));
        self.give_back(n, back);
    }

    fn give_back(&self, n: u64, all: impl IntoIterator<Item = frames::Back>) {
        let Some(hub) = self.hub_of(n) else {
            return;
        };
        for back in all {
            hub.tell(
                "release_backing_store",
                record! { page_id: back.page, bitmap_id: back.id },
            );
        }
    }

    /// An object of someone else, or what we have saved before a crash
    fn observed(&mut self, kind: &str, id: &str, props: &[Prop], is_new: bool) {
        if self.words.learn(kind, id, props, is_new) {
            return self.tell_all_actions();
        }
        match kind {
            "state" => {
                if let (Some(of), Some((_, n))) = (get(props, "for"), split(id)) {
                    let text = |name| get(props, name).unwrap_or_default().to_owned();
                    let before = Before {
                        state: id.rsplit(':').next().unwrap_or(id).to_owned(),
                        given: text("given"),
                        url: text("url"),
                    };
                    self.before.insert(of.to_owned(), before);
                    // New ones have other names.
                    self.next = self.next.max(n);
                }
            }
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
                let mut copies = self.copies.iter();
                if copies.any(|c| c.is_primary == is_primary && c.seat == seat) {
                    self.uncopy(is_primary);
                }
                self.others.retain(|o| o.id != id);
                let types = get(props, "types").unwrap_or_default().split(',');
                self.others.push(Others {
                    id: id.to_owned(),
                    types: types.map(|t| t.trim().to_owned()).collect(),
                    is_primary,
                });
            }
            _ => {}
        }
    }

    fn show_look(&self) {
        // Documents are black on white, whatever everything else is.
        let paper = Look {
            is_dark: false,
            ..self.look.clone()
        };
        for hub in &self.hubs {
            let look = match hub.place.is_document() {
                true => &paper,
                false => &self.look,
            };
            let info = crate::hub::info(look, &[]);
            hub.tell("ui_info_changed", record! { info: info });
        }
        for view in self.views.values().filter(|v| !v.place.is_document()) {
            self.view(
                view.n,
                "view_set_system_theme",
                record! { theme: theme::theme(&self.look) },
            );
            self.view(view.n, "view_update_interface_color_scheme", record! {});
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
        if sheet == before.sheet() {
            return;
        }
        let is_open = |n: &u64| self.views.get(n).is_some_and(|v| v.view.is_some());
        for hub in &self.hubs {
            let engine = hub.engine.as_ref();
            if engine.is_some_and(|engine| engine.set_sheet(&sheet))
                // One is enough, as all of them share the engine.
                && let Some(n) = self.views_of(&hub.place).iter().find(|n| is_open(n))
            {
                let shortcut = record! { shortcut: extension::SIGNAL };
                self.view(*n, "extension_command_activated", shortcut);
            }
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
        props.extend(is_primary.then(|| flag("primary")));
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

    /// Who has copied something in this engine. Its pages don't say it.
    fn seat_of(&self, hub: u64) -> String {
        let place = self.hub(hub).map(|h| &h.place);
        let mut views = self.views.values();
        let view = views.find(|v| Some(&v.place) == place && v.seat.is_some());
        view.and_then(|v| v.seat.clone())
            .unwrap_or_else(|| "compositor:seat".into())
    }

    fn request(&mut self, kind: &str, target: &str, props: &[Prop], asked: Asked) {
        let seq = self.id();
        self.asked.insert(seq, asked);
        self.out.batch(|em| em.request(kind, seq, target, props));
    }

    fn answered(&mut self, asked: Asked, props: &[Prop]) {
        match asked {
            Asked::Text(hub, request) => {
                let text = exchange::copied(props).unwrap_or_default();
                let text = String::from_utf8_lossy(&text).into_owned();
                self.tell(
                    hub,
                    "answer_clipboard_text",
                    record! { request_id: request, text: text },
                );
            }
            Asked::Item {
                hub,
                request,
                owner,
                left,
                kind,
                mut found,
            } => {
                found.extend(
                    exchange::copied(props).map(|data| exchange::representation(kind, data)),
                );
                self.read_item(hub, request, owner, left, found);
            }
            Asked::Opened(Some((hub, request))) => self.tell(
                hub,
                "external_url_launched",
                record! { request_id: request, launched: !has(props, "error") },
            ),
            Asked::Opened(None) => {}
            Asked::Write(number) => {
                let page = self.words.page_of(number);
                if let Some(here) = page.and_then(|(n, seat)| self.here(n, &seat)) {
                    let all = self.words.written(&here, number, props);
                    self.carry_out(here.t, all, &here.seat);
                }
            }
        }
    }

    fn read_text(&mut self, hub: u64, value: &Value) {
        let request = value.get("request_id").id();
        let is_primary = value.get("type").is("Selection");
        if let Some(own) = self.copies.iter().find(|c| c.is_primary == is_primary) {
            let mut items = own.items.iter();
            let text = items.find(|(kind, _)| kind.starts_with("text/plain"));
            let text = text
                .map(|(_, data)| String::from_utf8_lossy(data).into_owned())
                .unwrap_or_default();
            return self.tell(
                hub,
                "answer_clipboard_text",
                record! { request_id: request, text: text },
            );
        }
        let mut others = self.others.iter().rev();
        let other = others.find(|o| o.is_primary == is_primary);
        match other.map(|o| o.id.clone()) {
            Some(owner) => self.request(
                "paste",
                &owner,
                &[val("type", "text/plain")],
                Asked::Text(hub, request),
            ),
            None => self.tell(
                hub,
                "answer_clipboard_text",
                record! { request_id: request, text: "" },
            ),
        }
    }

    fn read_items(&mut self, hub: u64, value: &Value) {
        let request = value.get("request_id").id();
        if let Some(own) = self.copies.iter().find(|c| !c.is_primary) {
            let found = own.items.iter();
            let found = found.map(|(kind, data)| exchange::representation(kind, data.clone()));
            let found = found.collect();
            return self.read_item(hub, request, String::new(), Vec::new(), found);
        }
        let other = self.others.iter().rev().find(|o| !o.is_primary);
        let (owner, left) = other.map_or_else(Default::default, |other| {
            let is_there = |kind: &&str| byo::mime::choose(&other.types, kind).is_some();
            let left = exchange::COPIED.into_iter().filter(is_there).collect();
            (other.id.clone(), left)
        });
        self.read_item(hub, request, owner, left, Vec::new());
    }

    /// Read what someone else has copied, one type after the other.
    fn read_item(
        &mut self,
        hub: u64,
        request: u64,
        owner: String,
        mut left: Vec<&'static str>,
        found: Vec<Value>,
    ) {
        let Some(kind) = left.pop() else {
            let item = record! { system_clipboard_representation: found };
            return self.tell(
                hub,
                "answer_clipboard_item",
                record! { request_id: request, item: item },
            );
        };
        let target = owner.clone();
        let asked = Asked::Item {
            hub,
            request,
            owner,
            left,
            kind,
            found,
        };
        self.request("paste", &target, &[val("type", kind)], asked);
    }

    // What the engine says

    pub fn heard(&mut self, run: u64, name: &str, value: &Value) {
        let Some(at) = self.hubs.iter().position(|h| h.run == run) else {
            return;
        };
        let hub = self.hubs[at].number;
        if name.starts_with("view_") {
            let page = value.get("view_id").id();
            if let Some(n) = self.view_of(hub, page) {
                self.page_says(n, name, value);
                return self.settle(n);
            }
            let mut opened = self.opened.values_mut();
            if let Some(opened) = opened.find(|o| (o.hub, o.view) == (hub, page)) {
                if name == "view_state_changed" {
                    opened.state = value.get("state").clone();
                }
                return opened.said.push((name.to_owned(), value.clone()));
            }
            match name {
                "view_present_backing_store" => {
                    let (page, id) = (value.get("page_id").id(), value.get("bitmap_id").id());
                    let values = record! { page_id: page, bitmap_id: id as i32 };
                    self.tell(hub, "release_backing_store", values);
                }
                "view_open_new_view" => {
                    let new = value.get("new_view_id").id();
                    self.tell(hub, "destroy_view", record! { view_id: new });
                }
                _ => {
                    if let Some((message, values)) = exchange::refusal(page, name, value) {
                        self.tell(hub, message, values);
                    }
                }
            }
            return;
        }
        if let Some(answer) = self.words.spell(hub, name, value) {
            if let Some((message, values)) = answer {
                self.tell(hub, message, values);
            }
            return;
        }
        if self.hubs[at].place.is_document() {
            return self.document_says(hub, name, value);
        }
        let request = value.get("request_id").id();
        match name {
            "app_open_url_in_new_tab"
            | "app_open_navigation_in_new_tab"
            | "app_open_url_in_new_window"
            | "app_open_navigation_in_new_window"
            | "app_open_url_in_new_tab_from_notification" => {
                let url = match value.get("navigation") {
                    navigation if navigation.exists() => navigation.get("url"),
                    _ => value.get("url"),
                };
                let source = value.get("source_view_id");
                let source = source.exists().then(|| self.view_of(hub, source.id()));
                let place = self.hubs[at].place.clone();
                let n = source.flatten();
                let n = n.or_else(|| self.views_of(&place).first().copied());
                if let Some(n) = n {
                    self.link(n, &url.text(), "window");
                }
            }
            "app_open_view_in_new_tab" => {
                let page = value.get("view_id").id();
                self.tell(hub, "destroy_view", record! { view_id: page });
            }
            "app_focus_view_from_notification" => {
                if let Some(n) = self.view_of(hub, value.get("view_id").id()) {
                    self.offer(n, "raise", &[]);
                }
            }
            "app_set_clipboard_text" => {
                let is_primary = value.get("type").is("Selection");
                let text = value.get("text").text().into_bytes();
                let seat = self.seat_of(hub);
                self.copy(vec![(exchange::PLAIN.into(), text)], is_primary, &seat);
            }
            "app_insert_clipboard_item" => {
                let seat = self.seat_of(hub);
                self.copy(exchange::items(value), false, &seat);
            }
            "app_read_clipboard_text" => self.read_text(hub, value),
            "app_read_clipboard_item" => self.read_items(hub, value),
            "app_ask_user_for_download_path" => {
                let path = PathBuf::from(value.get("file").text());
                let name = path.file_name();
                let name = name
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let id = self.id();
                self.saving.insert(id, (hub, request));
                let folder = exchange::downloads_folder();
                let mut props = vec![
                    val("mode", "save"),
                    val("name", name),
                    val("folder", folder.to_string_lossy()),
                ];
                let window = self.hub(hub).and_then(|h| h.window.clone());
                props.extend(window.map(|w| val("parent", w)));
                self.page(|page| page.put("file-dialog", &format!("save-{id}"), &props));
            }
            "download_added" | "download_updated" => {
                let mut page = Page::new(());
                let wish = self.hubs[at]
                    .downloads
                    .update(value.get("download"), &mut page);
                page.send(&self.out);
                wish.into_iter().for_each(|wish| self.grant(hub, wish));
            }
            "download_removed" => {
                let mut page = Page::new(());
                self.hubs[at]
                    .downloads
                    .forget(value.get("id").id(), &mut page);
                page.send(&self.out);
            }
            "notification_show" => self.notify(at, value),
            "notification_close" => {
                let id = value.get("id").id();
                if self.hubs[at].notes.remove(&id) {
                    let id = self.hubs[at].id(&format!("note-{id}"));
                    self.page(|page| page.remove("notification", &id));
                }
            }
            "media_session_update" => self.media(at, value.get("state")),
            "external_url_resolve_handler" => {
                // Only what is asked about first, in a card
                let handler = self.opener.is_some().then_some(request);
                self.tell(
                    hub,
                    "external_url_handler_resolved",
                    record! { request_id: request, handler_id: handler, application_name: "another app", is_ladybird: false },
                );
            }
            "external_url_launch" => {
                let props = [val("url", value.get("url").text())];
                self.open_outside(&props, Some((hub, request)));
            }
            _ => {
                if let Some((message, values)) = exchange::app_refusal(name, value) {
                    self.tell(hub, message, values);
                }
            }
        }
    }

    /// A document can only be read, and what is in it copied. Everything else is refused.
    fn document_says(&mut self, hub: u64, name: &str, value: &Value) {
        let request = value.get("request_id").id();
        let (message, values) = match name {
            // This is how we get to know about links, see `html.rs`.
            "external_url_resolve_handler" => {
                let is_ours = html::link_of(&value.get("url").text()).is_some();
                let handler = is_ours.then_some(request);
                (
                    "external_url_handler_resolved",
                    record! { request_id: request, handler_id: handler, application_name: "the app", is_ladybird: false },
                )
            }
            "external_url_launch" => (
                "external_url_launched",
                record! { request_id: request, launched: false },
            ),
            "app_set_clipboard_text" => {
                let is_primary = value.get("type").is("Selection");
                let text = value.get("text").text().into_bytes();
                let seat = self.seat_of(hub);
                return self.copy(vec![(exchange::PLAIN.into(), text)], is_primary, &seat);
            }
            "app_insert_clipboard_item" => {
                let seat = self.seat_of(hub);
                return self.copy(exchange::items(value), false, &seat);
            }
            "app_read_clipboard_text" => (
                "answer_clipboard_text",
                record! { request_id: request, text: "" },
            ),
            "app_read_clipboard_item" => (
                "answer_clipboard_item",
                record! { request_id: request, item: record! {} },
            ),
            "app_ask_user_for_download_path" => {
                ("answer_download_path", record! { request_id: request })
            }
            "download_added" => (
                "cancel_download",
                record! { id: value.get("download").get("id").id() },
            ),
            "app_open_view_in_new_tab" => (
                "destroy_view",
                record! { view_id: value.get("view_id").id() },
            ),
            _ => match exchange::app_refusal(name, value) {
                Some(refusal) => refusal,
                None => return,
            },
        };
        self.tell(hub, message, values);
    }

    /// Someone has followed a link that isn't opened here. Only addresses that are for others are told.
    fn link(&mut self, n: u64, url: &str, reason: &str) {
        let is_fine =
            Url::parse(url).is_some() || ["mailto:", "tel:"].iter().any(|s| url.starts_with(s));
        if is_fine {
            let seat = self.views.get(&n).and_then(|v| v.seat.clone());
            let mut props = vec![val("url", url), val("reason", reason)];
            props.extend(seat.map(|s| val("seat", s)));
            self.offer(n, "link", &props);
        }
    }

    /// Something about a page that has a view
    fn page_says(&mut self, n: u64, name: &str, value: &Value) {
        let text = |name: &str| value.get(name).text();
        let answer = value.get("answer_id").id();
        let request = value.get("request_id").id();
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        let is_document = view.place.is_document();
        match name {
            "view_install_backing_stores" => view.frames.install(value),
            "view_add_backing_stores" => view.frames.add(value),
            "view_retire_backing_stores" => view.frames.retire(value),
            "view_present_backing_store" => {
                let back = view.frames.present(value);
                self.give_back(n, back);
            }
            "view_accept_presented_backing_store" => self.show_frame(n, value.get("damage_rect")),
            "view_navigation_load_start" => self.starts(n, &text("url")),
            "view_state_changed" => {
                let could_change = view.takes_text();
                self.learn(n, value.get("state"));
                let view = self.views.get(&n);
                // The engine shows the menu before it says what is typed in the field that was pressed.
                let about = view.and_then(|v| v.about.as_ref());
                if about.is_some_and(|about| about.get("is_editable").flag())
                    && view.is_some_and(|v| v.takes_text() != could_change)
                {
                    self.show_context(n);
                }
            }
            "view_selected_text" => {
                let seat = view.seat.clone().unwrap_or_default();
                if let Some(here) = self.here(n, &seat) {
                    let all = self.words.selected(&here, value);
                    self.carry_out(n, all, &seat);
                }
            }
            "view_favicon_change" => {
                let picture = frames::picture(value.get("favicon"));
                let data = picture.and_then(|p| p.shrink(ICON).to_png());
                let data = data.map(|d| base64(&d)).unwrap_or_default();
                self.offer(n, "icon", &[val("data", data)]);
            }
            "view_link_hover" => {
                let url = text("url");
                let url = html::link_of(&url).unwrap_or(url);
                self.offer(n, "hover", &[val("url", url)]);
            }
            "view_link_unhover" => {
                self.offer(n, "hover", &[]);
            }
            "view_page_background_color_change" => {
                view.background = Some(value.get("color").id() as u32);
            }
            "view_cursor_change" => self.set_cursor(n, value.get("cursor")),
            "view_finish_handling_key_event" => {
                // The page didn't want it.
                if let Some((n, props)) = self.pressed.remove(&value.get("input_id").id())
                    && value.get("event").get("type").is("KeyDown")
                {
                    self.offer(n, "key", &props);
                }
            }
            "view_release_input" => drop(self.pressed.remove(&value.get("input_id").id())),
            "view_find_in_page" => {
                let total = value.get("total_match_count");
                let props = match total.exists() {
                    true => vec![
                        val("at", value.get("current_match_index").id().to_string()),
                        val("total", total.id().to_string()),
                    ],
                    false => Vec::new(),
                };
                self.offer(n, "found", &props);
            }
            "view_request_external_url_confirmation" if is_document => {
                if let Some(url) = html::link_of(&text("url")) {
                    self.link(n, &url, "document");
                }
                self.view(
                    n,
                    "view_answer",
                    record! { answer_id: answer, answer: false },
                );
            }
            "view_web_content_crashed" => {
                view.asks.clear();
                view.is_loading = false;
                self.words.forget(n);
                self.wonder(n, Ask::Crashed);
            }
            "view_request_alert" => self.wonder(n, Ask::Alert(text("message"))),
            "view_request_confirm" => self.wonder(n, Ask::Confirm(text("message"))),
            "view_request_prompt" => {
                self.wonder(n, Ask::Prompt(text("message"), text("default_value")))
            }
            "view_request_accept_dialog" => self.decide(n, "yes", ""),
            "view_request_dismiss_dialog" => self.decide(n, "no", ""),
            "view_request_before_unload" => {
                self.offer(n, "asks", &[]);
                self.wonder(n, Ask::Leave(answer));
            }
            "view_request_external_url_confirmation" => self.wonder(
                n,
                Ask::Outside {
                    answer,
                    url: text("url"),
                },
            ),
            "view_request_paste_confirmation" => self.wonder(n, Ask::Paste(answer)),
            "view_cancel_paste_confirmation" => {
                view.asks.retain(|ask| !matches!(ask, Ask::Paste(_)));
            }
            "view_request_permission" => {
                let request = value.get("request").clone();
                self.view(
                    n,
                    "view_did_show_permission_prompt",
                    record! { request: request.clone() },
                );
                self.wonder(n, Ask::Permission { answer, request });
            }
            "view_cancel_permission_prompt" => {
                let name = value.get("request").get("name").text();
                view.asks.retain(|ask| {
                    !matches!(ask, Ask::Permission { request, .. } if request.get("name").text() == name)
                });
            }
            "view_request_authentication" => self.wonder(
                n,
                Ask::Login {
                    request,
                    url: text("url"),
                },
            ),
            "view_cancel_authentication_request" => {
                view.asks
                    .retain(|ask| !matches!(ask, Ask::Login { request: id, .. } if *id == request));
            }
            "view_request_color_picker" => {
                let color = value.get("current_color").id() & 0xff_ffff;
                self.wonder(n, Ask::Color(format!("#{color:06x}")));
            }
            "view_request_date_picker" => self.wonder(
                n,
                Ask::Date {
                    kind: text("input_type"),
                    value: text("value"),
                },
            ),
            "view_request_file_picker" if is_document => {
                self.view(n, "view_file_picker_closed", record! {});
            }
            "view_request_file_picker" => {
                let mut props = vec![val("mode", "open")];
                props.extend(view.settings.window.as_deref().map(|w| val("parent", w)));
                if value.get("allow_multiple_files").is("Yes") {
                    props.push(flag("multiple"));
                }
                props.extend(exchange::filters(value).map(|f| val("filters", f)));
                view.has_dialog = true;
                self.page(|page| page.put("file-dialog", &format!("files-{n}"), &props));
            }
            "view_request_select_dropdown" => self.pick(n, value),
            "view_close_select_dropdown" => {
                if view.picking.take().is_some() {
                    self.page(|page| page.remove("popup", &format!("pick-{n}")));
                }
            }
            "view_request_context_menu" => self.context(n, value.get("request")),
            "view_open_new_view" => self.open_beside(n, value),
            "view_close" | "view_discard" => self.tell_app(n, "close", &[]),
            "view_activate_tab" | "view_activate_tab_and_window" | "view_restore_window" => {
                self.offer(n, "raise", &[]);
            }
            "view_fullscreen_window" => {
                if is_document || !self.offer(n, "fullscreen", &[flag("on")]) {
                    self.view(n, "view_deny_fullscreen_window", record! {});
                }
            }
            "view_exit_fullscreen_window" => {
                self.offer(n, "fullscreen", &[]);
            }
            "view_screen_wake_lock_state_changed" => {
                view.is_awake = value.get("state").text() != "Released";
            }
            _ => {
                let page = value.get("view_id").id();
                if let (Some((message, values)), Some(hub)) =
                    (exchange::refusal(page, name, value), self.hub_of(n))
                {
                    hub.tell(message, values);
                }
            }
        }
    }

    /// Whether the page of a view may go there
    fn may_go(view: &View, url: &str) -> bool {
        let settings = &view.settings;
        let Some(url) = Url::parse(url) else {
            // `about:` and `data:`, which is also what the engine calls a document
            return !url.starts_with("file:");
        };
        if settings.is_untrusted {
            return false;
        }
        // One that the first page isn't in makes no sense.
        let first = Url::parse(&settings.url);
        let is_right = |scope: &&Url| first.is_none_or(|first| first.is_within(scope));
        let scope = settings.scope.as_ref().filter(is_right);
        scope.is_none_or(|scope| url.is_within(scope))
    }

    /// A page begins to load. This is the only thing that the engine says before it does, so it is stopped then.
    fn starts(&mut self, n: u64, url: &str) {
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        if Self::may_go(view, url) {
            view.refused.clear();
            return;
        }
        url.clone_into(&mut view.refused);
        let is_document = view.settings.is_untrusted;
        self.view(n, "view_stop_loading", record! {});
        match is_document {
            // Links in documents never get here, so this is something else, and isn't told as one.
            true => tracing::warn!("a document wanted to open another page"),
            false => self.link(n, url, "scope"),
        }
    }

    fn learn(&mut self, n: u64, state: &Value) {
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        let old = view.url.clone();
        view.learn(state);
        // The address of a document is none, as far as the app is concerned.
        if view.settings.html.is_some() && Url::parse(&view.url).is_none() {
            view.url.clear();
        }
        if view.url == old {
            return;
        }
        let url = view.url.clone();
        if Self::may_go(view, &url) {
            return self.keep(n);
        }
        // It is there already, such as after being sent on by another page.
        let is_new = std::mem::replace(&mut view.refused, url.clone()) != url;
        let (is_document, can_back) = (view.settings.is_untrusted, view.can_back);
        view.url = old;
        if is_document {
            return self.load(n);
        }
        if is_new {
            self.link(n, &url, "scope");
        }
        match can_back {
            true => self.view(
                n,
                "view_traverse_the_history_by_delta",
                record! { delta: -1 },
            ),
            // The first page has sent us on. It would do that again.
            false => {
                self.view(n, "view_stop_loading", record! {});
                let text = format!(
                    "This website redirects to {}, which can’t be opened here.",
                    address::site(&url)
                );
                if let Some(view) = self.views.get_mut(&n) {
                    view.trouble = Some(Trouble::Failed(text));
                }
            }
        }
    }

    /// A page has opened another one.
    fn open_beside(&mut self, n: u64, value: &Value) {
        let page = value.get("new_view_id").id();
        let state = value.get("new_view_state");
        let url = state.get("url").text();
        let hub = self.hub_of(n).map(|h| h.number).unwrap_or_default();
        let is_document = self.views.get(&n).is_some_and(|v| v.place.is_document());
        let hints = value.get("hints");
        let id = self.id();
        let mut props = vec![val("page", id.to_string()), val("url", &*url)];
        props.extend(hints.get("popup").flag().then(|| flag("popup")));
        for name in ["width", "height"] {
            let side = hints.get(name).number();
            props.extend((side > 0.0).then(|| val(name, side.to_string())));
        }
        if !is_document && self.offer(n, "window", &props) {
            let opened = Opened {
                hub,
                view: page,
                state: state.clone(),
                since: Instant::now(),
                said: Vec::new(),
            };
            self.opened.insert(id, opened);
            return;
        }
        self.tell(hub, "destroy_view", record! { view_id: page });
        if !is_document {
            self.link(n, &url, "window");
        }
    }

    fn show_frame(&mut self, n: u64, damage: &Value) {
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        // The first one is new for the compositor, whatever has changed.
        let Some(props) = view.frames.show(view.has_picture.then_some(damage)) else {
            return;
        };
        let is_new = !std::mem::replace(&mut view.has_picture, true);
        let id = view.pixels();
        self.page(|page| match is_new {
            true => {
                let is_set = |p: &Prop| !matches!(p, Prop::Remove { .. });
                let props: Vec<Prop> = props.into_iter().filter(is_set).collect();
                page.put("buffer", &id, &props);
            }
            false => page.patch("buffer", &id, &props),
        });
    }

    fn set_cursor(&mut self, n: u64, cursor: &Value) {
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        let own = match cursor {
            Value::Variant(1, image) => {
                frames::cursor(image.get("bitmap")).map(|c| (c, image.get("hotspot").clone()))
            }
            _ => None,
        };
        let id = format!("pointer-{n}");
        match own {
            Some(((props, pixels), hotspot)) => {
                view.drawn_cursor = Some(pixels);
                let side = |name| hotspot.get(name).number();
                view.cursor = format!("$buf({id}) {} {}", side("x"), side("y"));
                self.page(|page| page.put("buffer", &id, &props));
            }
            None => {
                keys::cursor(&cursor.text()).clone_into(&mut view.cursor);
                if view.drawn_cursor.take().is_some() {
                    self.settle(n);
                    self.page(|page| page.remove("buffer", &id));
                }
            }
        }
    }

    // Questions and menus

    fn wonder(&mut self, n: u64, ask: Ask) {
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        // Nobody is asked anything by a document. If it has crashed, though, someone should know.
        if view.place.is_document() && !matches!(ask, Ask::Crashed) {
            if let Some((message, values)) = ask.answer("no", &[]) {
                self.view(n, message, values);
            }
            return;
        }
        view.asks.push_back(ask);
        // Others may be typing elsewhere.
        if let Some(seat) = view.seat.clone().filter(|_| view.asks.len() == 1) {
            self.settle(n);
            self.focus(n, &seat);
        }
    }

    /// Someone has pressed a button of the card in front of a page.
    fn decide(&mut self, n: u64, button: &str, seat: &str) {
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        let Some(ask) = view.asks.pop_front() else {
            return;
        };
        let typed = std::mem::take(&mut view.typed);
        let fields = ask.fields().into_iter().enumerate();
        let fields = fields.map(|(i, (_, value, _))| typed.get(&i).cloned().unwrap_or(value));
        let fields: Vec<String> = fields.collect();
        let has_html = view.settings.html.is_some();
        match (&ask, button) {
            (Ask::Crashed, "yes") if has_html => self.load(n),
            (Ask::Crashed, "yes") => self.view(n, "view_reload", record! { bypass_cache: "No" }),
            (Ask::Crashed, _) => self.tell_app(n, "close", &[]),
            // Whoever has tried to close it again while it was open can start over.
            (Ask::Leave(_), "no") => drop(self.offer(n, "asks", &[])),
            _ => {}
        }
        if let Some((name, values)) = ask.answer(button, &fields) {
            self.view(n, name, values);
        }
        self.settle(n);
        if !seat.is_empty() {
            self.focus(n, seat);
        }
    }

    /// The menu of a `select`
    fn pick(&mut self, n: u64, value: &Value) {
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        view.set_spot(value.get("select_rect"));
        let had_menu = view.picking.replace(value.get("request_id").id()).is_some();
        let items = value.get("items").list();
        if items.is_empty() || view.place.is_document() {
            return self.picked(n, None);
        }
        self.settle(n);
        let at = [val("at", format!("spot-{n}")), flag("match-width")];
        self.page(|page| {
            if had_menu {
                page.remove("popup", &format!("pick-{n}"));
            }
            page.put_with("popup", &format!("pick-{n}"), &at, |page| {
                cards::options("", n, items, page)
            });
        });
    }

    fn picked(&mut self, n: u64, id: Option<u32>) {
        let request = self.views.get_mut(&n).and_then(|v| v.picking.take());
        if let Some(request) = request {
            self.view(
                n,
                "view_select_dropdown_closed",
                record! { request_id: request, selected_item_id: id },
            );
            self.page(|page| page.remove("popup", &format!("pick-{n}")));
        }
    }

    fn context(&mut self, n: u64, request: &Value) {
        self.release_navigations(n);
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        view.set_spot(request.get("widget_position"));
        view.about = Some(request.clone());
        self.settle(n);
        self.show_context(n);
    }

    fn show_context(&mut self, n: u64) {
        let about = self.views.get(&n).and_then(|v| v.about.clone());
        let Some((request, here)) = about.zip(self.here(n, "")) else {
            return;
        };
        let view = self.views.get_mut(&n);
        if view.is_some_and(|v| v.fingers.delays(&request)) {
            return;
        }
        let [first, last] = self.words.menu(&here, &request);
        let items = menu(&self.views[&n], &request);
        let selected = request.get("selected_text").text();
        let can_search = self.opener.is_some()
            && !here.is_private
            && !request.get("is_editable").flag()
            && !selected.trim().is_empty();
        let search =
            can_search.then(|| MenuItem::about("search", "Search the Web for", &selected, ""));
        let id_of = |name: &str| format!("ctx-{name}-{n}");
        let at = [val("at", format!("spot-{n}"))];
        self.page(|page| {
            page.put_with("popup", &format!("context-{n}"), &at, |page| {
                text_tools::draw(page, &first, &id_of);
                for (i, group) in items.iter().enumerate() {
                    if i > 0 {
                        let line = [val("type", "separator")];
                        page.put("menu-item", &format!("ctx-line-{i}-{n}"), &line);
                    }
                    for (name, label) in group {
                        let props = [val("label", *label)];
                        page.put("menu-item", &format!("ctx-{name}-{n}"), &props);
                    }
                }
                text_tools::draw(page, search.as_slice(), &id_of);
                text_tools::draw(page, &last, &id_of);
            })
        });
    }

    /// The engine keeps what it needs for the links in a menu until they are used, or not.
    fn release_navigations(&mut self, n: u64) {
        let Some(about) = self.views.get_mut(&n).and_then(|v| v.about.take()) else {
            return;
        };
        for name in ["link_navigation", "navigation"] {
            let navigation = about.get(name);
            if navigation.exists()
                && let Some(hub) = self.hub_of(n)
            {
                hub.tell(
                    "release_held_source_of_navigation",
                    record! { navigation_id: navigation.get("navigation_id").text() },
                );
            }
        }
    }

    /// Something from the menu of the right button
    fn act(&mut self, n: u64, name: &str, seat: &str) -> bool {
        let about = self.views.get(&n).and_then(|v| v.about.clone());
        let Some(about) = about else {
            return false;
        };
        if name == "search" {
            let url = address::search(&self.search, &about.get("selected_text").text());
            self.open_outside(&[val("url", url)], None);
            return true;
        }
        if self.choose_words(n, name, seat, true) {
            return true;
        }
        let link = about.get("link_navigation").get("url").text();
        let link = html::link_of(&link).unwrap_or(link);
        let thing = about.get("navigation").get("url").text();
        let save = |url: String, kind: Option<String>| record! { url: url, prompt_for_path: true, image_mime_type: kind };
        let (message, values) = match name {
            "link-open" => {
                self.link(n, &link, "menu");
                return true;
            }
            "link-copy" => {
                let items = vec![(exchange::PLAIN.to_owned(), link.into_bytes())];
                self.copy(items, false, seat);
                return true;
            }
            "link-save" => ("view_download_url", save(link, None)),
            "thing-save" => {
                let kind = about.get("image_mime_type");
                let kind = kind.exists().then(|| kind.text());
                ("view_download_url", save(thing, kind))
            }
            "image-copy" => ("view_copy_context_menu_image", record! {}),
            "back" => ("view_traverse_the_history_by_delta", record! { delta: -1 }),
            "forward" => ("view_traverse_the_history_by_delta", record! { delta: 1 }),
            "reload" => ("view_reload", record! { bypass_cache: "No" }),
            "undo" => ("view_undo", record! {}),
            "redo" => ("view_redo", record! {}),
            "cut" => ("view_cut_selection", record! {}),
            "copy" => ("view_copy_selection", record! {}),
            "paste" => ("view_paste", record! { paste_mode: "AllMimeTypes" }),
            "select-all" => ("view_select_all", record! {}),
            _ => return false,
        };
        self.view(n, message, values);
        true
    }

    /// Something was chosen in the standard Edit menu. Returns whether that is known.
    fn edit(&mut self, n: u64, name: &str, seat: &str) -> bool {
        if matches!(name, "speak" | "stop-speaking" | "dictate") {
            return self.choose_words(n, name, seat, false);
        }
        let Some(view) = self.views.get(&n).filter(|v| v.can_do(name)) else {
            return false;
        };
        let id = view.id.clone();
        match name {
            "select-all" => self.message("select", &id, &[]),
            "paste-plain" => self.message("paste", &id, &[flag("plain")]),
            name => self.message(name, &id, &[]),
        }
        true
    }

    // Around pages

    fn notify(&mut self, at: usize, value: &Value) {
        let id = value.get("id").id();
        let mut page = Page::new(());
        let hub = &mut self.hubs[at];
        if value.get("replaces").exists() {
            let old = value.get("replaces").id();
            if hub.notes.remove(&old) {
                page.remove("notification", &hub.id(&format!("note-{old}")));
            }
        }
        let data = value.get("data");
        let mut props = vec![
            val("app", &*hub.app.0),
            val("app-id", &*hub.app.1),
            val("summary", clean(&data.get("title").text(), 200)),
            val("body", clean(&data.get("body").text(), 1000)),
            flag("default"),
        ];
        if data.get("require_interaction").flag() {
            props.push(val("timeout", "0"));
        }
        hub.notes.insert(id);
        page.put("notification", &hub.id(&format!("note-{id}")), &props);
        hub.tell("notification_shown", record! { id: id });
        page.send(&self.out);
    }

    fn media(&mut self, at: usize, state: &Value) {
        let hub = &mut self.hubs[at];
        let id = hub.id("player");
        let old = hub.player.take();
        let mut page = Page::new(());
        if state.exists() {
            let mut props = exchange::player(state, &hub.app.0, &hub.app.1);
            let picture = frames::picture(state.get("artwork"));
            hub.player = picture.map(|p| self.out.lock().upload(&p));
            props.extend(hub.player.as_ref().map(|image| image.prop("image")));
            page.put("media-player", &id, &props);
        } else {
            page.remove("media-player", &id);
        }
        page.send(&self.out);
        if let Some(old) = old {
            self.out.lock().forget(old);
        }
    }

    fn open_outside(&mut self, props: &[Prop], request: Option<(u64, u64)>) {
        match self.opener.clone() {
            Some(opener) => self.request("open", &opener, props, Asked::Opened(request)),
            None => self.answered(Asked::Opened(request), &[val("error", "unhandled")]),
        }
    }

    fn grant(&mut self, hub: u64, wish: Wish) {
        match wish {
            Wish::Tell(name, values) => self.tell(hub, name, values),
            Wish::Open(path) => {
                self.open_outside(&[val("paths", path.to_string_lossy())], None);
            }
        }
    }

    // What someone does

    /// A key while a page has the focus. What the page doesn't get goes on to what the app has around it.
    fn key(&mut self, n: u64, is_down: bool, props: &[Prop]) -> bool {
        let Some(view) = self.views.get(&n) else {
            return false;
        };
        let mut own = view.settings.keys.iter();
        let is_for_app = own.any(|keys| is_shortcut(keys, props));
        if is_down && (is_for_app || view.view.is_none() || !view.asks.is_empty()) {
            return false;
        }
        let is_full = view.settings.is_full;
        if is_full && is_down && get(props, "key") == Some("Escape") {
            self.view(n, "view_exit_fullscreen", record! {});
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
            false => {
                let pressed = self.replaced.remove(&code);
                pressed.unwrap_or_else(|| props.to_vec())
            }
        };
        let id = self.id();
        if is_down {
            self.pressed.insert(id, (n, props.to_vec()));
        }
        self.view(
            n,
            "view_enqueue_key_event",
            record! { input_id: id, event: keys::key(is_down, &sent) },
        );
        true
    }

    /// Returns the answer to an event of a page.
    fn page_event(&mut self, n: u64, kind: &str, props: &[Prop]) -> Vec<Prop> {
        let Some(view) = self.views.get_mut(&n) else {
            return handled(false);
        };
        match kind {
            "pointerdown" => {
                view.is_for_window = view.is_for_window_at(props);
                if view.is_for_window {
                    // What nobody takes at the top of a window moves it.
                    return handled(false);
                }
            }
            "pointerup" | "pointercancel" if std::mem::take(&mut view.is_for_window) => {
                return handled(false);
            }
            "click" | "dblclick" => return handled(!view.is_for_window_at(props)),
            _ => {}
        }
        if let Some(outcome) = view.fingers.follow(kind, props) {
            return self.follow_finger(n, outcome);
        }
        match kind {
            "pointercancel" => self.mouse_event(n, "pointerup", &keys::cancelled(props), None),
            _ => self.mouse_event(n, kind, props, None),
        }
    }

    /// A finger is made into a mouse for the page.
    fn follow_finger(&mut self, n: u64, outcome: Outcome) -> Vec<Prop> {
        for step in outcome.steps {
            self.mouse_event(n, step.kind, &step.props, step.count);
        }
        if outcome.shows_menu {
            self.show_context(n);
        }
        let mut answer = handled(true);
        answer.extend(outcome.captures.then(|| flag("capture")));
        answer
    }

    /// What someone does in a page, besides what fingers mean. `clicks` is how many presses in a row this is, if that is
    /// known.
    fn mouse_event(
        &mut self,
        n: u64,
        kind: &str,
        props: &[Prop],
        clicks: Option<i32>,
    ) -> Vec<Prop> {
        let Some(view) = self.views.get_mut(&n) else {
            return handled(false);
        };
        let ratio = view.ratio;
        let seat = get(props, "seat").unwrap_or_default().to_owned();
        let mouse = match kind {
            "pointerdown" => "MouseDown",
            "pointerup" => "MouseUp",
            "pointermove" => "MouseMove",
            "pointerleave" => "MouseLeave",
            "keydown" | "keyup" => return handled(self.key(n, kind == "keydown", props)),
            "scroll" => {
                let is_elastic = !self.look.theme.has_hard_ends();
                if !view.fingers.is_news(props, is_elastic) {
                    return handled(true);
                }
                let id = self.id();
                self.view(
                    n,
                    "view_enqueue_mouse_event",
                    record! { input_id: id, event: keys::wheel(props, ratio, is_elastic) },
                );
                return handled(true);
            }
            "pinch" => {
                let event = keys::pinch(props, ratio);
                let is_known = event.is_some();
                if let Some(event) = event {
                    self.view(n, "view_enqueue_pinch_event", record! { event: event });
                }
                return handled(is_known);
            }
            "focus" | "blur" => {
                let has_focus = kind == "focus";
                let had_focus = view.seat.is_some();
                view.seat = has_focus.then_some(seat);
                view.is_over = has(props, "over");
                let page = view.view;
                if has_focus {
                    self.tell_actions(n);
                } else {
                    view.said_actions.clear();
                    self.replaced.clear();
                    if had_focus {
                        self.page(|page| page.remove("app-actions", &format!("edit-{n}")));
                    }
                }
                self.view(
                    n,
                    "view_set_has_system_focus",
                    record! { has_system_focus: has_focus },
                );
                if let Some(hub) = self.hub_of(n).filter(|_| has_focus) {
                    hub.tell("active_view_changed", record! { view_id: page });
                }
                return handled(true);
            }
            "textinput" => {
                let count = |name| number(props, name).unwrap_or(0.0) as i32;
                let (before, after) = (count("delete-before"), count("delete-after"));
                let text = get(props, "text").unwrap_or_default();
                self.view(
                    n,
                    "view_commit_text_from_input_method",
                    record! { text: text, replacement_start: -before, replacement_length: before + after },
                );
                return handled(true);
            }
            "composition" => {
                let caret = view.ime.get("caret_rect").clone();
                view.set_spot(&caret);
                self.view(
                    n,
                    "view_set_marked_text_from_input_method",
                    record! { text: get(props, "text").unwrap_or_default() },
                );
                return handled(true);
            }
            _ => return handled(false),
        };
        let clicks = clicks.unwrap_or_else(|| match kind {
            "pointerdown" => view.count(props, Instant::now()),
            "pointerup" => view.last_count(),
            _ => 0,
        });
        if matches!(kind, "pointerdown" | "pointerup") {
            view.pointer = number(props, "x").zip(number(props, "y"));
        }
        if kind == "pointerdown" {
            let is_document = view.settings.is_untrusted;
            if number(props, "button") == Some(2.0)
                && let Some(here) = self.here(n, &seat)
            {
                self.words.pressed(&here);
            }
            self.page(|page| page.focus(&format!("page-{n}"), &seat));
            let delta = match number(props, "button").map(|b| b as i32) {
                Some(3) => -1,
                Some(4) => 1,
                _ => 0,
            };
            if delta != 0 {
                if !is_document {
                    self.view(
                        n,
                        "view_traverse_the_history_by_delta",
                        record! { delta: delta },
                    );
                }
                return handled(true);
            }
        }
        let id = self.id();
        self.view(
            n,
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

    /// Something about a notification, a download or a player of an engine
    fn hub_event(&mut self, hub: u64, id: &str, kind: &str, props: &[Prop]) -> bool {
        if id == "player" {
            if kind == "activate" {
                let place = self.hub(hub).map(|h| h.place.clone());
                let mut views = self.views.values();
                let loud = views.find(|v| Some(&v.place) == place.as_ref() && v.is_audible);
                let loud = loud.map(|v| v.n);
                return loud.is_some_and(|n| self.offer(n, "raise", &[]));
            }
            let Some(action) = exchange::media_action(kind) else {
                return false;
            };
            let to = number(props, "position").map(|p| p / 1000.0);
            self.tell(
                hub,
                "media_session_action",
                record! { action: action, seek_time: to },
            );
            return true;
        }
        let Some((name, number)) = split(id) else {
            return false;
        };
        if name == "note" {
            let by_user = get(props, "reason") == Some("dismissed");
            match kind {
                "activate" => self.tell(hub, "notification_clicked", record! { id: number }),
                "close" => self.tell(
                    hub,
                    "notification_closed",
                    record! { id: number, by_user: by_user },
                ),
                _ => return false,
            }
            if let Some(hub) = self.hub_mut(hub) {
                hub.notes.remove(&number);
            }
            self.page(|page| page.remove("notification", &format!("h{hub}-{id}")));
            return true;
        }
        let mut page = Page::new(());
        let Some(at) = self.hubs.iter().position(|h| h.number == hub) else {
            return false;
        };
        let wishes = self.hubs[at].downloads.event(name, number, kind, &mut page);
        page.send(&self.out);
        wishes.into_iter().for_each(|wish| self.grant(hub, wish));
        true
    }

    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> Vec<Prop> {
        let seat = get(props, "seat").unwrap_or_default().to_owned();
        let seat = seat.as_str();
        if let Some((hub, id)) = of_hub(id) {
            return handled(self.hub_event(hub, id, kind, props));
        }
        if self.installer.event(kind, id, &self.out) {
            self.installer_changed();
            return handled(true);
        }
        if id == WISH {
            self.look.wish(props);
            return handled(true);
        }
        if id == SEARCH {
            let search = get(props, "value").unwrap_or(address::ENGINES[0].0);
            search.clone_into(&mut self.search);
            return handled(true);
        }
        if self.words.setting(id, props) {
            return handled(true);
        }
        let Some((name, n)) = split(id) else {
            return handled(false);
        };
        if let Some(all) = self.words.event(name, n, kind, props) {
            self.carry_out(n, all, seat);
            return handled(true);
        }
        let is_known = match (name, kind) {
            ("page", _) => return self.page_event(n, kind, props),
            ("edit", "activate-action") => {
                self.edit(n, get(props, "name").unwrap_or_default(), seat)
            }
            ("root", "resize") => {
                let side = |name| number(props, name).unwrap_or(0.0);
                let space = (side("width"), side("height"));
                if space.0 >= 1.0
                    && space.1 >= 1.0
                    && let Some(view) = self.views.get_mut(&n)
                {
                    (view.space, view.ratio) = (space, side("scale").max(0.1));
                    self.fit(n);
                }
                true
            }
            ("card", "keydown") => {
                let ask = self.views.get(&n).and_then(|v| v.asks.front());
                let buttons = ask.map(Ask::buttons).unwrap_or_default();
                let chosen = match get(props, "key") {
                    Some("Enter") => buttons.last(),
                    Some("Escape") => buttons.first(),
                    _ => None,
                };
                if let Some((name, ..)) = chosen {
                    self.decide(n, name, seat);
                }
                chosen.is_some()
            }
            ("veil", _) => true,
            ("files", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", id));
                if let Some(view) = self.views.get_mut(&n) {
                    view.has_dialog = false;
                }
                let files = exchange::chosen_files(get(props, "paths").unwrap_or_default());
                self.view(
                    n,
                    "view_file_picker_closed",
                    record! { selected_files: files },
                );
                true
            }
            ("save", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", id));
                let path = get(props, "paths").and_then(|p| p.lines().next());
                let path = path.map(|p| p.as_bytes().to_vec());
                if let Some((hub, request)) = self.saving.remove(&n) {
                    self.tell(
                        hub,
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
            ("context", "close") => {
                self.page(|page| page.remove("popup", id));
                self.release_navigations(n);
                true
            }
            (
                "do-get-component" | "do-stop-component" | "do-component-info"
                | "do-show-components",
                "press",
            ) => {
                self.installer.act(&name["do-".len()..], &self.out);
                self.installer_changed();
                true
            }
            ("do-again", "press") => {
                // The address may be wrong, instead of the engine.
                let has_engine = self.hub_of(n).is_some_and(|h| h.trouble.is_none());
                match has_engine {
                    true => {
                        if let Some(view) = self.views.get_mut(&n) {
                            view.trouble = None;
                        }
                        self.load(n);
                    }
                    false => self.again(),
                }
                true
            }
            _ => self.press(name, n, kind, props, seat),
        };
        handled(is_known)
    }

    /// Buttons, fields and menus, which have what they do in their names
    fn press(&mut self, name: &str, n: u64, kind: &str, props: &[Prop], seat: &str) -> bool {
        let Some((what, rest)) = name.split_once('-') else {
            return false;
        };
        match (what, kind) {
            ("ctx", "activate") => self.act(n, rest, seat),
            ("option", "activate") => {
                self.picked(n, rest.parse().ok());
                true
            }
            ("say", "press") => {
                self.decide(n, rest, seat);
                true
            }
            ("field", "input" | "change") => {
                let value = get(props, "value").unwrap_or_default().to_owned();
                if let (Some(view), Ok(at)) = (self.views.get_mut(&n), rest.parse()) {
                    view.typed.insert(at, value);
                }
                true
            }
            _ => false,
        }
    }

    /// What is around the caret, for input methods, and what is selected, for dictionaries
    fn text_context(&mut self, n: u64, seq: u64, seat: &str) {
        if let Some(view) = self.views.get_mut(&n) {
            if view.takes_text() {
                let caret = view.ime.get("caret_rect").clone();
                view.set_spot(&caret);
            } else if let Some((x, y)) = view.pointer {
                view.spot = Some([x, y, 1.0, 1.0]);
            }
            self.settle(n);
        }
        let is_there = self.views.get(&n).is_some_and(|v| v.view.is_some());
        let here = self.here(n, seat).filter(|_| is_there);
        let answer = match here.map(|here| self.words.context(&here, seq)) {
            Some(Ok(answer)) => answer,
            Some(Err(all)) => return self.carry_out(n, all, seat),
            None => vec![val("error", "unhandled")],
        };
        self.out
            .batch(|em| em.response("text-context", seq, &answer));
    }
}

/// End an engine in a thread, as it saves cookies and so on first.
fn finish(engine: Boxed, temporary: Option<PathBuf>) -> JoinHandle<()> {
    std::thread::spawn(move || {
        drop(engine);
        if let Some(folder) = temporary
            && let Err(error) = std::fs::remove_dir_all(&folder)
        {
            tracing::warn!("can't remove {}: {error}", folder.display());
        }
    })
}

/// The menu of the right button, in groups
fn menu(view: &View, request: &Value) -> Vec<Vec<(&'static str, &'static str)>> {
    let is_document = view.place.is_document();
    let has = |name: &str| request.get(name).exists();
    let mut groups = Vec::new();
    if has("link_navigation") {
        let mut link = Vec::new();
        if view.settings.wants("link") && !is_document {
            link.push(("link-open", "Open Link in Browser"));
        }
        link.push(("link-copy", "Copy Link"));
        if !is_document {
            link.push(("link-save", "Save Link As…"));
        }
        groups.push(link);
    }
    if has("navigation") && request.get("kind").is("Image") {
        let mut image = Vec::new();
        if !is_document {
            image.push(("thing-save", "Save Image As…"));
        }
        if request.get("image_can_be_copied").flag() {
            image.push(("image-copy", "Copy Image"));
        }
        groups.push(image);
    }
    let selected = request.get("selected_text").text();
    if request.get("is_editable").flag() {
        groups.push(vec![("undo", "Undo"), ("redo", "Redo")]);
        groups.push(vec![
            ("cut", "Cut"),
            ("copy", "Copy"),
            ("paste", "Paste"),
            ("select-all", "Select All"),
        ]);
    } else if !selected.trim().is_empty() {
        groups.push(vec![("copy", "Copy")]);
    }
    groups.retain(|group: &Vec<_>| !group.is_empty());
    if groups.is_empty() {
        let mut steps = Vec::new();
        if view.can_back && !is_document {
            steps.push(("back", "Back"));
        }
        if view.can_forward && !is_document {
            steps.push(("forward", "Forward"));
        }
        if !is_document {
            steps.push(("reload", "Reload"));
            groups.push(steps);
        }
        groups.push(vec![("select-all", "Select All")]);
    }
    groups
}

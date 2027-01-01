//! Widgets: small pieces of other programs that are shown somewhere else, and are drawn ahead of time. See `WIDGETS.md`.
//!
//! Those programs are *providers*. They are started when something has to be drawn and ended again after that, or say it
//! while they run anyway. Whoever has a place for widgets only makes a `widget-board` or `widget-view`.

mod board;
mod manifest;
mod store;
mod surface;
mod ui;

use byo_kit::tr;
use std::collections::hash_map::{self, DefaultHasher};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use byo::pipes::Io;
use byo::protocol::RequestKind;
use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::formats::{self, Since};
use byo_kit::objects::{is, local, owner, text};
use byo_kit::out::{Image, SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_kit::watch::Watch;
use byo_kit::widgets::Size;
use byo_kit::{context, icons, opening};

use board::{Dragged, Editing};
use manifest::Manifests;
use store::{Kept, Placed, Said, Store};
use surface::Drawn;
use ui::{Does, Element, Lower, Timeline};

const VIEW: &str = "widget-view";
const BOARD: &str = "widget-board";
const LIVE_ICON: &str = "live-icon";
/// For `byo-apps`, see `badges.rs` there
const BADGE: &str = "app-badge";

const OBSERVED: [&str; 12] = [
    "widget-provider",
    "widget-content",
    "widget-settings",
    "widget-watcher",
    "application",
    "task",
    "notification",
    "tray-item",
    // What is written in widgets
    "region",
    "process",
    // Answers of the settings, see `setting`
    "setting",
    "app",
];

/// The place that exists already
const CONTROL_CENTER: &str = "control-center";

/// What is there before anyone has changed it
const FIRST: [(&str, Size); 4] = [
    ("clock.analog", Size::Small),
    ("calendar.month", Size::Small),
    ("weather.forecast", Size::Medium),
    ("calendar.next", Size::Medium),
];

/// How much of an icon its tile fills, as with those that `byo-icons` draws
const TILE: f64 = 0.94;

/// How long a provider has to say what it shows, in seconds
const PATIENCE: i64 = 15;
/// A provider with nothing to do is ended after that.
const IDLE: i64 = 20;
/// If it doesn't say when it wants to be asked again
const USUAL: i64 = 30 * 60;
/// The least time between two questions, if someone sees it and the provider may know that, and otherwise
const SOON: i64 = 60;
const LATER: i64 = 15 * 60;
/// The same while nobody sees it. It is asked again once someone does.
const UNSEEN: i64 = 60 * 60;
/// So many providers can start at the same time.
const MOST_STARTING: usize = 4;
/// The clock can be changed, and the computer can sleep.
const LONGEST: i64 = 60;
/// Hands of clocks are turned from the same time for so long. Their angles would be too large after that.
const TURNS: i64 = 86400;
/// Of an icon, which is drawn for this many pixels
const CANVAS: f64 = 128.0;

/// Something that a provider draws
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Key {
    Placed(String),
    /// The icon of this app
    Icon(String),
    /// How much is new in this app
    Badge(String),
}

impl Key {
    fn name(&self) -> String {
        match self {
            Self::Placed(id) => format!("widget:{id}"),
            Self::Icon(app) => format!("icon:{app}"),
            Self::Badge(app) => format!("badge:{app}"),
        }
    }
}

/// What a `widget-view` shows
#[derive(Debug, Clone, PartialEq)]
enum Source {
    Key(Key),
    /// A prop of an object that belongs to someone else, such as a `task`
    Of(String, String),
}

#[derive(Debug, Clone, PartialEq)]
enum Shows {
    View(Source),
    Board(String),
}

/// An object that is drawn here
#[derive(Debug)]
struct Root {
    number: u64,
    shows: Shows,
    class: String,
    /// Of an icon, and its shape
    size: Option<f64>,
    shape: String,
    width: f64,
    is_dark: bool,
    is_hidden: bool,
    editing: Option<Editing>,
    drawn: Drawn,
    does: HashMap<String, (Option<Key>, Does)>,
    /// When something in it changes by itself
    next: Option<i64>,
    base: i64,
}

impl Root {
    fn id(&self) -> String {
        format!("b{}", self.number)
    }
}

/// What is known about what a provider draws
#[derive(Debug, Default)]
struct Known {
    timeline: Timeline,
    got: i64,
    reload: Option<i64>,
    /// When it was last tried, and how often that hasn't worked
    tried: i64,
    failed: u32,
    wanted: bool,
    /// The number of the question
    asked: Option<u64>,
}

/// A program that draws widgets
#[derive(Debug, Default)]
struct Provider {
    /// Its object, once it is there
    object: Option<String>,
    /// What the orchestrator calls it, if it was started here
    process: Option<String>,
    start: Option<u64>,
    started: i64,
    used: i64,
    version: String,
    /// Events for it, once it is there
    events: Vec<(&'static str, Vec<Prop>)>,
}

struct Widgets {
    out: SharedOut,
    store: Store,
    kept: Kept,
    manifests: Manifests,
    tree: ObjectTree,
    /// By the ID of what was made somewhere
    roots: HashMap<String, Root>,
    next_root: u64,
    known: BTreeMap<Key, Known>,
    /// What others say about their own objects, as it was read
    attached: HashMap<(String, String), Option<Timeline>>,
    providers: HashMap<String, Provider>,
    images: HashMap<u64, Image>,
    /// What people see now, so that providers hear of what is new
    seen: HashSet<Key>,
    icons: HashSet<String>,
    /// What was said about these apps
    badges: HashMap<String, String>,
    has_live_icons: bool,
    requests: u64,
    events: u64,
    /// What to draw again
    changed: HashSet<String>,
    /// What a menu is open for: the board, and the widget
    menu: Option<(String, String)>,
    /// The language and formats that everything was asked for with, once that is known
    language: Option<Since>,
    now: i64,
}

fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

/// The frame of a widget, without what it is made of
fn frame_class(size: Size) -> &'static str {
    match size {
        Size::Mini => {
            "relative w-full h-full overflow-clip flex-col skin-widget skin-widget-shape p-2.5"
        }
        _ => "relative w-full h-full overflow-clip flex-col skin-widget skin-widget-shape p-3.5",
    }
}

/// What reaches the edges has to be cut off at the corners. That takes a layer of its own, so only those have it that say
/// so with `p-0`.
fn cut(class: &str) -> Option<Prop> {
    let reaches = class.split_whitespace().any(|c| c == "p-0");
    reaches.then(|| val("clip-corners", "true"))
}

/// The corners of an icon. What is inside is only cut off at ones in pixels.
fn round(shape: &str, size: f64) -> String {
    let part = match shape {
        "circle" => 0.5,
        "none" | "rounded" => 0.22,
        _ => 0.24,
    };
    format!("rounded-[{:.1}px]", part * TILE * size)
}

impl Widgets {
    fn new(out: SharedOut, store: Store, manifests: Manifests, now: i64) -> Self {
        let kept = store.kept();
        let mut this = Self {
            out,
            kept,
            store,
            manifests,
            tree: ObjectTree::new(),
            roots: HashMap::new(),
            next_root: 0,
            known: BTreeMap::new(),
            attached: HashMap::new(),
            providers: HashMap::new(),
            images: HashMap::new(),
            seen: HashSet::new(),
            icons: HashSet::new(),
            badges: HashMap::new(),
            has_live_icons: true,
            requests: 0,
            events: 0,
            changed: HashSet::new(),
            menu: None,
            language: None,
            now,
        };
        formats::observe(&this.out);
        this.out.batch(|em| {
            em.claim_many(&[VIEW, BOARD])?;
            em.observe_many(&OBSERVED)
        });
        this.out.page(|page| {
            let setting = [
                val("domain", "widgets"),
                val("key", "live-icons"),
                val("default", "true"),
            ];
            page.put("setting", "live-icons", &setting);
        });
        let keys: Vec<Key> = this
            .kept
            .widget
            .iter()
            .map(|w| Key::Placed(w.id.clone()))
            .collect();
        keys.into_iter().for_each(|k| this.remember(k));
        this
    }

    /// Begin with what was there the last time.
    fn remember(&mut self, key: Key) {
        let said = self.store.said(&key.name());
        let timeline = said.as_ref().and_then(|s| Timeline::read(&s.entries).ok());
        let known = match (said, timeline) {
            (Some(said), Some(timeline)) => Known {
                timeline,
                got: said.got.min(self.now),
                reload: said.reload,
                ..Known::default()
            },
            _ => Known::default(),
        };
        self.known.insert(key, known);
    }

    fn placed(&self, id: &str) -> Option<&Placed> {
        self.kept.widget.iter().find(|w| w.id == id)
    }

    /// The manifest, and what the provider calls the widget or icon
    fn kind_of(&self, key: &Key) -> Option<(String, String)> {
        match key {
            Key::Placed(id) => {
                let kind = &self.placed(id)?.kind;
                let (manifest, widget) = self.manifests.widget(kind)?;
                Some((manifest.name.clone(), widget.id.clone()))
            }
            Key::Icon(app) => {
                let (manifest, icon) = self.manifests.icon(app)?;
                Some((manifest.name.clone(), icon.widget.clone()))
            }
            Key::Badge(app) => {
                let (manifest, badge) = self.manifests.badge(app)?;
                Some((manifest.name.clone(), badge.widget.clone()))
            }
        }
    }

    fn is_live(&self, key: &Key) -> bool {
        match key {
            Key::Placed(id) => {
                let widget = self.placed(id).and_then(|p| self.manifests.widget(&p.kind));
                widget.is_some_and(|(_, w)| w.live)
            }
            Key::Icon(app) => self.manifests.icon(app).is_some_and(|(_, i)| i.live),
            Key::Badge(_) => false,
        }
    }

    // -- What is there ------------------------------------------------------------------------

    fn commands(&mut self, commands: Vec<Command>) {
        self.tree.apply(&commands, str::to_owned, |_, _| ());
        if formats::is_new(&commands) {
            self.hear_language();
        }
        for command in commands {
            self.command(command);
        }
    }

    /// Everything is asked for again if there is another language, or another way to write times and numbers.
    fn hear_language(&mut self) {
        let Some(since) = &mut self.language else {
            // What was kept is as they were the last time.
            self.language = Some(Since::now());
            return;
        };
        if !since.has_changed() {
            return;
        }
        self.changed.extend(self.roots.keys().cloned());
        self.ask_again(|_| true);
    }

    /// Something else is in all widgets of these providers. What nobody sees now is only asked for once someone does.
    fn ask_again(&mut self, is_of: impl Fn(&str) -> bool) {
        let all: Vec<Key> = self.known.keys().cloned().collect();
        for key in all {
            if self.kind_of(&key).is_some_and(|(m, _)| is_of(&m)) {
                match self.seen.contains(&key) || matches!(key, Key::Badge(_)) {
                    true => self.want(&key),
                    false => self.known.entry(key).or_default().reload = Some(self.now),
                }
            }
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Request {
                kind: RequestKind::Expand,
                seq,
                targets,
                props,
            } => {
                let id = targets.first().map(|t| t.to_string()).unwrap_or_default();
                self.expand(seq, &id, &props);
            }
            Command::Request { kind, seq, .. } => {
                let error = [val("error", "unhandled")];
                self.out.batch(|em| em.response(kind.as_str(), seq, &error));
            }
            Command::Response {
                kind, seq, props, ..
            } => match kind.as_str() {
                "timeline" => self.said(seq, &props),
                "start" => self.started(seq, &props),
                _ => {}
            },
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let id = local(&id).to_owned();
                let kind = kind.as_str();
                let (is_handled, captures) = self.event(kind, &id, &props);
                let mut ack = vec![val("handled", is_handled.to_string())];
                ack.extend(captures.then(|| val("capture", "true")));
                self.out.batch(|em| em.ack(kind, seq, ack.as_slice()));
            }
            Command::Upsert { kind, id, .. } | Command::Patch { kind, id, .. } => {
                self.is_there(&kind, &id);
            }
            Command::Destroy { kind, id } => self.is_gone(&kind, &id),
            _ => {}
        }
    }

    fn prop(&self, id: &str, name: &str) -> String {
        let object = self.tree.get(&id.to_owned());
        object.map(|o| text(o, name).to_owned()).unwrap_or_default()
    }

    /// Whether `client` may say something about what this provider draws
    fn is_of(&self, manifest: &str, client: &str) -> bool {
        self.manifests
            .get(manifest)
            .is_some_and(|m| m.is_provider(client))
    }

    fn is_there(&mut self, kind: &str, id: &str) {
        match kind {
            "widget-provider" => {
                let name = self.prop(id, "name");
                if !self.is_of(&name, owner(id)) {
                    return tracing::warn!("{id} isn't the provider of “{name}”");
                }
                let version = self.prop(id, "version");
                let now = self.now;
                let provider = self.providers.entry(name.clone()).or_default();
                let is_new = provider.object.as_deref() != Some(id);
                if is_new {
                    provider.object = Some(id.to_owned());
                    provider.used = now;
                    provider.version = version;
                    self.send_events(&name);
                } else if provider.version != version {
                    provider.version = version;
                    self.ask_again(|m| m == name);
                }
            }
            "widget-watcher" => {
                for name in self.providers_of(owner(id)) {
                    if self.kept.watching.insert(name) {
                        self.store.keep(&self.kept);
                    }
                }
            }
            "widget-settings" => {
                let (widget, config) = (self.prop(id, "widget"), self.prop(id, "config"));
                let name = self.kind_of(&Key::Placed(widget.clone())).map(|(m, _)| m);
                if !name.is_some_and(|m| self.is_of(&m, owner(id))) || config.len() > 64 * 1024 {
                    return;
                }
                let placed = self.kept.widget.iter_mut().find(|w| w.id == widget);
                if let Some(placed) = placed.filter(|p| p.config != config) {
                    placed.config = config;
                    self.store.keep(&self.kept);
                    self.want(&Key::Placed(widget));
                }
            }
            "widget-content" => self.pushed(id),
            "task" | "notification" | "tray-item" => self.object_changed(id),
            "application" | "app" | "process" => {
                self.follow_icons();
                self.follow_badges();
            }
            "region" => self.changed.extend(self.roots.keys().cloned()),
            _ => {}
        }
    }

    fn is_gone(&mut self, kind: &str, id: &str) {
        match kind {
            VIEW | BOARD => {
                self.roots.remove(id);
            }
            "widget-provider" => {
                let now = self.now;
                for provider in self.providers.values_mut() {
                    if provider.object.as_deref() == Some(id) {
                        *provider = Provider {
                            used: now,
                            ..Provider::default()
                        };
                    }
                }
                // What it hasn't answered is asked for again.
                let is_left = |k: &Known| k.asked.is_some();
                let left: Vec<Key> = self
                    .known
                    .iter()
                    .filter(|(_, k)| is_left(k))
                    .map(|(k, _)| k.clone())
                    .collect();
                for key in left {
                    let Some((name, _)) = self.kind_of(&key) else {
                        continue;
                    };
                    if self.providers.get(&name).is_none_or(|p| p.object.is_none()) {
                        self.failed(&key);
                    }
                }
            }
            "widget-content" => self.follow_icons(),
            "task" | "notification" | "tray-item" => self.object_changed(id),
            "application" | "app" | "process" => {
                self.follow_icons();
                self.follow_badges();
            }
            _ => {}
        }
    }

    /// The providers that a program is
    fn providers_of(&self, client: &str) -> Vec<String> {
        let of = self.manifests.all().filter(|m| m.is_provider(client));
        of.map(|m| m.name.clone()).collect()
    }

    /// An object of someone else has something else in its props.
    fn object_changed(&mut self, id: &str) {
        self.attached.retain(|(of, _), _| of != id);
        for (root, shown) in &self.roots {
            if matches!(&shown.shows, Shows::View(Source::Of(of, _)) if of == id) {
                self.changed.insert(root.clone());
            }
        }
    }

    /// A program says by itself what is shown, as long as it runs.
    fn pushed(&mut self, id: &str) {
        let (app, kind) = (self.prop(id, "icon-of"), self.prop(id, "kind"));
        let client = owner(id).to_owned();
        if !app.is_empty() {
            return self.follow_icons();
        }
        let Some((manifest, _)) = self.manifests.widget(&kind) else {
            return;
        };
        if !manifest.is_provider(&client) {
            return tracing::warn!("{id} can't draw {kind}");
        }
        let of_kind = self.kept.widget.iter().filter(|w| w.kind == kind);
        let keys: Vec<Key> = of_kind.map(|w| Key::Placed(w.id.clone())).collect();
        let entries = self.prop(id, "entries");
        for key in keys {
            match entries.is_empty() {
                // An app only says that something has changed, and its provider knows what.
                true if self.seen.contains(&key) => self.want(&key),
                true => self.known.entry(key).or_default().reload = Some(self.now),
                false => self.take(&key, &[val("entries", &*entries)]),
            }
        }
    }

    /// What an app that runs has said about its own icon
    fn own_icon(&self, app: &str) -> Option<&str> {
        let all = self.tree.objects_of_type("widget-content").into_iter();
        let own = all.filter(|c| text(c, "icon-of") == app);
        let process = format!("app-{app}");
        let is_its = |client: &str| {
            let rest = client.strip_prefix(&process);
            rest.is_some_and(|r| {
                r.is_empty() || r.starts_with('-') && r[1..].chars().all(|c| c.is_ascii_digit())
            }) || self
                .manifests
                .icon(app)
                .is_some_and(|(m, _)| m.is_provider(client))
        };
        own.filter(|c| is_its(owner(&c.id))).map(|c| &*c.id).next()
    }

    /// Which icons are drawn here now
    fn follow_icons(&mut self) {
        let mut wanted = HashSet::new();
        if self.has_live_icons {
            let apps: Vec<(String, bool)> = self
                .tree
                .objects_of_type("application")
                .into_iter()
                .map(|a| (local(&a.id).to_owned(), is(a, "running")))
                .collect();
            for (app, is_running) in apps {
                if let Some(content) = self.own_icon(&app) {
                    let (entries, key) = (self.prop(content, "entries"), Key::Icon(app.clone()));
                    self.take(&key, &[val("entries", entries)]);
                    wanted.insert(app);
                    continue;
                }
                let icon = self
                    .manifests
                    .icon(&app)
                    .map(|(_, icon)| icon.while_running);
                if icon.is_some_and(|while_running| is_running || !while_running) {
                    wanted.insert(app);
                }
            }
        }
        let known = self.known.keys().filter_map(|key| match key {
            Key::Icon(app) if !wanted.contains(app) => Some(app.clone()),
            _ => None,
        });
        for app in known.collect::<Vec<_>>() {
            self.known.remove(&Key::Icon(app.clone()));
            if self.icons.remove(&app) {
                self.out
                    .page(|page| page.remove(LIVE_ICON, &format!("live-{app}")));
            }
        }
        for app in wanted {
            let key = Key::Icon(app);
            if !self.known.contains_key(&key) {
                self.remember(key.clone());
                self.show_icon(&key);
            }
        }
    }

    /// Which badges are asked for here: those of all apps that are there, as nobody would have to see them first
    fn follow_badges(&mut self) {
        let apps = self.tree.objects_of_type("application").into_iter();
        let wanted: HashSet<String> = apps
            .map(|a| local(&a.id).to_owned())
            .filter(|app| self.manifests.badge(app).is_some())
            .collect();
        let gone = self.known.keys().filter_map(|key| match key {
            Key::Badge(app) if !wanted.contains(app) => Some(app.clone()),
            _ => None,
        });
        for app in gone.collect::<Vec<_>>() {
            self.known.remove(&Key::Badge(app.clone()));
            if self.badges.remove(&app).is_some() {
                let id = format!("badge-{app}");
                self.out.page(|page| page.remove(BADGE, &id));
            }
        }
        for app in wanted {
            let key = Key::Badge(app);
            if !self.known.contains_key(&key) {
                self.remember(key);
            }
        }
    }

    /// Say what badges are now, as far as that is known. Returns when one of them is another.
    fn show_badges(&mut self) -> Option<i64> {
        let mut next: Option<i64> = None;
        for (key, known) in &self.known {
            let Key::Badge(app) = key else { continue };
            next = next.into_iter().chain(known.timeline.next(self.now)).min();
            if known.got == 0 {
                continue;
            }
            let entry = known.timeline.now(self.now).filter(|e| e.at <= self.now);
            let count = entry.map(|e| e.badge.as_str());
            // Without a number, it would be a dot.
            let count = count.filter(|c| !c.is_empty()).unwrap_or("0");
            if self.badges.get(app).is_some_and(|old| old == count) {
                continue;
            }
            self.badges.insert(app.clone(), count.to_owned());
            let props = [val("for", &**app), val("count", count)];
            let id = format!("badge-{app}");
            self.out.page(|page| page.put(BADGE, &id, &props));
        }
        next
    }

    /// Say that there is an icon while there is something to see. Otherwise, the app has the one that it always has.
    fn show_icon(&mut self, key: &Key) {
        let Key::Icon(app) = key else {
            return;
        };
        let has_some = self
            .known
            .get(key)
            .is_some_and(|k| !k.timeline.entries.is_empty());
        if has_some && self.icons.insert(app.clone()) {
            let props = [val("for", &**app)];
            self.out
                .page(|page| page.put(LIVE_ICON, &format!("live-{app}"), &props));
        } else if !has_some && self.icons.remove(app) {
            self.out
                .page(|page| page.remove(LIVE_ICON, &format!("live-{app}")));
        }
    }

    // -- Providers ----------------------------------------------------------------------------

    /// Ask for something, now or once the provider is there.
    fn want(&mut self, key: &Key) {
        self.known.entry(key.clone()).or_default().wanted = true;
    }

    fn failed(&mut self, key: &Key) {
        let now = self.now;
        let known = self.known.entry(key.clone()).or_default();
        known.asked = None;
        known.wanted = false;
        known.failed += 1;
        known.tried = now;
        self.redraw(key);
    }

    fn may_watch(&self, manifest: &str) -> bool {
        self.kept.watching.contains(manifest)
    }

    /// When something has to be asked for again
    fn due(&self, key: &Key) -> Option<i64> {
        let known = self.known.get(key)?;
        let (manifest, _) = self.kind_of(key)?;
        let manifest = self.manifests.get(&manifest)?;
        if known.asked.is_some() {
            return None;
        }
        // Nobody can be started for it.
        let is_there = self
            .providers
            .get(&manifest.name)
            .is_some_and(|p| p.object.is_some());
        if !is_there && manifest.command.is_empty() {
            return None;
        }
        if known.failed > 0 {
            let pause = 60_i64 << known.failed.min(6);
            return Some(known.tried + pause);
        }
        if known.wanted || known.got == 0 {
            return Some(self.now);
        }
        let is_icon = matches!(key, Key::Icon(_));
        let is_seen = self.seen.contains(key);
        // What someone sees can't be told from how often somebody is asked who may not know it.
        let least = match (self.may_watch(&manifest.name) || is_icon, is_seen) {
            (true, true) => SOON,
            (true, false) => UNSEEN,
            (false, _) => LATER,
        };
        Some(
            known
                .reload
                .unwrap_or(known.got + USUAL)
                .max(known.got + least),
        )
    }

    fn request(&mut self) -> u64 {
        self.requests += 1;
        self.requests
    }

    fn start(&mut self, name: &str) {
        let starting = self
            .providers
            .values()
            .filter(|p| p.object.is_none() && p.start.is_some())
            .count();
        let now = self.now;
        let Some(manifest) = self.manifests.get(name) else {
            return;
        };
        let props = [
            val("name", manifest.process()),
            val("command", &*manifest.command),
        ];
        let provider = self.providers.entry(name.to_owned()).or_default();
        if provider.start.is_some() || starting >= MOST_STARTING {
            return;
        }
        self.requests += 1;
        provider.start = Some(self.requests);
        provider.started = now;
        let seq = self.requests;
        self.out
            .batch(|em| em.request("start", seq, "orchestrator:session", &props));
    }

    fn started(&mut self, seq: u64, props: &[Prop]) {
        let provider = self
            .providers
            .iter_mut()
            .find(|(_, p)| p.start == Some(seq));
        let Some((name, provider)) = provider else {
            return;
        };
        match get(props, "process") {
            Some(process) => provider.process = Some(process.to_owned()),
            None => {
                let (name, error) = (name.clone(), get(props, "error").unwrap_or_default());
                tracing::warn!("can't start the widgets “{name}”: {error}");
                self.providers.remove(&name);
                self.nothing_from(&name);
            }
        }
    }

    /// A provider hasn't started, or doesn't answer.
    fn nothing_from(&mut self, name: &str) {
        let all: Vec<Key> = self.known.keys().cloned().collect();
        for key in all {
            let is_waiting = self.due(&key).is_some_and(|d| d <= self.now);
            if is_waiting && self.kind_of(&key).is_some_and(|(m, _)| m == name) {
                self.failed(&key);
            }
        }
    }

    fn ask(&mut self, key: &Key) {
        let Some((name, kind)) = self.kind_of(key) else {
            return;
        };
        let Some(object) = self.providers.get(&name).and_then(|p| p.object.clone()) else {
            return self.start(&name);
        };
        let mut props = vec![val("kind", kind)];
        props.extend(self.about(key));
        if self.may_watch(&name) && self.seen.contains(key) {
            props.push(flag("visible"));
        }
        let seq = self.request();
        self.out
            .batch(|em| em.request("timeline", seq, &object, &props));
        let now = self.now;
        if let Some(provider) = self.providers.get_mut(&name) {
            provider.used = now;
        }
        let known = self.known.entry(key.clone()).or_default();
        known.asked = Some(seq);
        known.wanted = false;
        known.tried = now;
    }

    /// The props that say which widget it is
    fn about(&self, key: &Key) -> Vec<Prop> {
        let Key::Placed(id) = key else {
            if matches!(key, Key::Badge(_)) {
                return vec![val("size", "badge")];
            }
            return vec![
                val("size", "icon"),
                val("width", "128"),
                val("height", "128"),
            ];
        };
        let Some(placed) = self.placed(id) else {
            return Vec::new();
        };
        let size = Size::of(&placed.size).unwrap_or_default();
        let board = |r: &&Root| matches!(&r.shows, Shows::Board(p) if *p == placed.place);
        let width = self
            .roots
            .values()
            .find(board)
            .map_or(board::WIDTH, |r| r.width);
        let (width, height) = board::size(size, width);
        vec![
            val("id", &**id),
            val("size", size.name()),
            val("width", width.to_string()),
            val("height", height.to_string()),
            val("config", &*placed.config),
        ]
    }

    /// The answer to `?timeline`
    fn said(&mut self, seq: u64, props: &[Prop]) {
        let key = self.known.iter().find(|(_, k)| k.asked == Some(seq));
        let Some(key) = key.map(|(key, _)| key.clone()) else {
            return;
        };
        if let Some((name, _)) = self.kind_of(&key) {
            // One that didn't make a `widget-watcher` by now isn't allowed to, or doesn't want to.
            let client = self.providers.get(&name).and_then(|p| p.object.as_deref());
            let client = client.map(owner).unwrap_or_default();
            let watchers = self.tree.objects_of_type("widget-watcher");
            let is_watching = watchers.iter().any(|w| owner(&w.id) == client);
            if !is_watching && self.kept.watching.remove(&name) {
                self.store.keep(&self.kept);
            }
        }
        if has(props, "error") || !has(props, "entries") {
            return self.failed(&key);
        }
        self.take(&key, props);
    }

    /// Show what a provider has said.
    fn take(&mut self, key: &Key, props: &[Prop]) {
        let said = Said {
            got: self.now,
            reload: number(props, "reload").map(|r| r as i64),
            entries: get(props, "entries").unwrap_or_default().to_owned(),
        };
        let timeline = match Timeline::read(&said.entries) {
            Ok(timeline) => timeline,
            Err(e) => {
                tracing::warn!("{} can't be shown: {e}", key.name());
                return self.failed(key);
            }
        };
        let known = self.known.entry(key.clone()).or_default();
        let is_other = known.timeline != timeline || known.failed > 0 || known.got == 0;
        // It can have been wanted again since it was asked.
        *known = Known {
            timeline,
            got: said.got,
            reload: said.reload,
            wanted: known.wanted && known.asked.is_some(),
            ..Known::default()
        };
        if is_other {
            self.store.remember(&key.name(), &said);
            self.show_icon(key);
            self.redraw(key);
        }
    }

    /// Tell a provider something, and start it for that if it doesn't run.
    fn tell(&mut self, key: &Key, kind: &'static str, more: Vec<Prop>) {
        let Some((name, widget)) = self.kind_of(key) else {
            return;
        };
        let mut props = vec![val("kind", widget)];
        props.extend(self.about(key));
        props.extend(more);
        let provider = self.providers.entry(name.clone()).or_default();
        provider.events.push((kind, props));
        match provider.object.is_some() {
            true => self.send_events(&name),
            false => self.start(&name),
        }
    }

    fn send_events(&mut self, name: &str) {
        let now = self.now;
        let Some(provider) = self.providers.get_mut(name) else {
            return;
        };
        let Some(object) = provider.object.clone() else {
            return;
        };
        provider.used = now;
        for (kind, props) in std::mem::take(&mut provider.events) {
            self.events += 1;
            let seq = self.events;
            self.out.batch(|em| em.event(kind, seq, &object, &props));
        }
    }

    /// Whether a provider that was started here has to go on
    fn is_busy(&self, name: &str, provider: &Provider) -> bool {
        let client = provider.object.as_deref().map(owner).unwrap_or_default();
        let has = |kind: &str| {
            let all = self.tree.objects_of_type(kind);
            all.iter().any(|o| owner(&o.id) == client)
        };
        let is_waited_for = |(key, known): (&Key, &Known)| {
            let is_shown = self.seen.contains(key) && self.is_live(key);
            let may_know = self.may_watch(name) || matches!(key, Key::Icon(_));
            let is_its = || self.kind_of(key).is_some_and(|(m, _)| m == name);
            (known.asked.is_some() || known.wanted || is_shown && may_know) && is_its()
        };
        // Such as a timer that runs
        provider.used + IDLE > self.now
            || ["task", "widget-settings"].into_iter().any(has)
            || self.known.iter().any(is_waited_for)
    }

    // -- Drawing ------------------------------------------------------------------------------

    fn expand(&mut self, seq: u64, id: &str, props: &[Prop]) {
        let text = |name| get(props, name).unwrap_or_default().to_owned();
        let old = self.roots.remove(id);
        let number = old.as_ref().map(|r| r.number).unwrap_or_else(|| {
            self.next_root += 1;
            self.next_root
        });
        let shows = match get(props, "kind") == Some(BOARD) {
            true => {
                let place = Some(text("place")).filter(|p| !p.is_empty());
                let place = place.unwrap_or_else(|| CONTROL_CENTER.to_owned());
                self.begin(&place);
                Shows::Board(place)
            }
            false => match get(props, "icon") {
                Some(app) => Shows::View(Source::Key(Key::Icon(app.to_owned()))),
                None => {
                    let part = Some(text("part")).filter(|p| !p.is_empty());
                    let part = part.unwrap_or_else(|| "ui".to_owned());
                    Shows::View(Source::Of(text("of"), part))
                }
            },
        };
        let (width, editing) = old.map_or((board::WIDTH, None), |o| (o.width, o.editing));
        let root = Root {
            number,
            shows,
            class: text("class"),
            size: byo_kit::props::number(props, "size").map(|s| s.clamp(8.0, 512.0)),
            shape: text("shape"),
            width,
            is_dark: has(props, "dark"),
            is_hidden: has(props, "hidden"),
            editing,
            drawn: Drawn::default(),
            does: HashMap::new(),
            next: None,
            base: self.now,
        };
        self.roots.insert(id.to_owned(), root);
        let elements = self.elements(id);
        let mut page = Page::new(());
        if let Some(root) = self.roots.get_mut(id) {
            let name = root.id();
            let mut view = vec![val("class", outside(root))];
            if matches!(root.shows, Shows::Board(_)) {
                view.push(val("events", "resize"));
            }
            view.extend(root.is_hidden.then(|| flag("hidden")));
            let drawn = &mut root.drawn;
            page.put_with("view", &name, &view, |page| {
                drawn.draw(&name, &elements, page)
            });
        }
        let mut body = format!("\n.expand {seq} {{").into_bytes();
        body.extend(page.commands);
        body.extend(b"\n}");
        self.out.lock().send(&body);
        self.changed.remove(id);
    }

    /// What a place has before anyone has changed it
    fn begin(&mut self, place: &str) {
        if !self.kept.begun.insert(place.to_owned()) {
            return;
        }
        if place == CONTROL_CENTER {
            for (kind, size) in FIRST {
                if self.manifests.widget(kind).is_some() {
                    self.add(kind, place, Some(size));
                }
            }
        }
        self.store.keep(&self.kept);
    }

    fn add(&mut self, kind: &str, place: &str, size: Option<Size>) {
        let Some((_, widget)) = self.manifests.widget(kind) else {
            return;
        };
        let size = size.or(widget.sizes().first().copied()).unwrap_or_default();
        let number = |w: &Placed| w.id.strip_prefix('w').and_then(|n| n.parse::<u64>().ok());
        let last = self
            .kept
            .widget
            .iter()
            .filter_map(number)
            .max()
            .unwrap_or(0);
        let id = format!("w{}", last + 1);
        self.kept.widget.push(Placed {
            id: id.clone(),
            kind: kind.to_owned(),
            place: place.to_owned(),
            size: size.name().to_owned(),
            config: String::new(),
        });
        self.known.insert(Key::Placed(id), Known::default());
        self.store.keep(&self.kept);
    }

    fn redraw(&mut self, key: &Key) {
        let place = match key {
            Key::Placed(id) => self.placed(id).map(|p| p.place.clone()),
            Key::Icon(_) | Key::Badge(_) => None,
        };
        for (id, root) in &self.roots {
            let has_it = match &root.shows {
                Shows::View(Source::Key(own)) => own == key,
                Shows::View(Source::Of(..)) => false,
                Shows::Board(own) => Some(own) == place.as_ref(),
            };
            if has_it {
                self.changed.insert(id.clone());
            }
        }
    }

    /// Draw everything again that has changed.
    fn flush(&mut self) {
        let changed: Vec<String> = self.changed.drain().collect();
        let mut page = Page::new(());
        for id in changed {
            let now = self.now;
            let Some(root) = self.roots.get_mut(&id) else {
                continue;
            };
            let mut is_over = false;
            if root.base + TURNS < now {
                root.base = now;
                is_over = true;
            }
            let elements = self.elements(&id);
            if let Some(root) = self.roots.get_mut(&id) {
                let name = root.id();
                // The hands of a clock would turn back otherwise.
                if is_over {
                    root.drawn.update(&name, &[], &mut page);
                }
                root.drawn.update(&name, &elements, &mut page);
            }
        }
        page.send(&self.out);
        self.forget_images();
    }

    /// The elements in a root
    fn elements(&mut self, id: &str) -> Vec<Element> {
        let Some(mut root) = self.roots.remove(id) else {
            return Vec::new();
        };
        root.does.clear();
        root.next = None;
        let elements = match root.shows.clone() {
            Shows::View(source) => self.content(&mut root, &source),
            Shows::Board(place) => self.board(&mut root, &place),
        };
        self.roots.insert(id.to_owned(), root);
        elements
    }

    fn content(&mut self, root: &mut Root, source: &Source) -> Vec<Element> {
        let name = root.id();
        let scale = root.size.map_or(1.0, |s| s * TILE / CANVAS);
        let (entry, key) = match source {
            Source::Key(key) => {
                let known = self.known.get(key);
                let entry = known.and_then(|k| k.timeline.now(self.now));
                root.next = known.and_then(|k| k.timeline.next(self.now));
                (entry.cloned(), Some(key.clone()))
            }
            Source::Of(of, part) => {
                let text = self.prop(of, part);
                let attached = self.attached.entry((of.clone(), part.clone()));
                let timeline = attached.or_insert_with(|| {
                    let read = Timeline::read(&text);
                    read.inspect_err(|e| tracing::warn!("{of} can't be shown: {e}"))
                        .ok()
                });
                root.next = timeline.as_ref().and_then(|t| t.next(self.now));
                (
                    timeline.as_ref().and_then(|t| t.now(self.now)).cloned(),
                    None,
                )
            }
        };
        let Some(entry) = entry else {
            return Vec::new();
        };
        let prefix = format!("{name}-");
        let inside = self.lower(root, key, &prefix, &entry.nodes, scale, root.size.is_some());
        let Some(size) = root.size else {
            return inside;
        };
        let class = self.icon_class(&entry.class, size);
        let class = format!(
            "relative shrink-0 w-[94%] h-[94%] overflow-clip flex-col {} {class}",
            round(&root.shape, size)
        );
        let mut frame = board::view(format!("{name}-f"), class, inside);
        frame.props.extend(cut(&entry.class));
        // It can't be that of an app, which could be this one.
        let names = entry.name.split_whitespace();
        let names: Vec<_> = names.filter(|n| !n.starts_with("app:")).collect();
        if names.is_empty() {
            return vec![frame];
        }
        let mut props = vec![
            val("name", names.join(" ")),
            val("size", size.round().to_string()),
            flag("tile"),
        ];
        if !root.shape.is_empty() {
            props.push(val("app-icon-shape", &*root.shape));
        }
        if !entry.background.is_empty() {
            props.push(val("background", &*entry.background));
        }
        vec![ui::Element {
            kind: "icon",
            id: format!("{name}-p"),
            props,
            children: vec![frame],
        }]
    }

    /// The background of an icon, whose corners are as large as it is
    fn icon_class(&self, class: &str, size: f64) -> String {
        let edge = (size / 48.0).clamp(0.3, 2.0);
        format!("relief-[{edge:.2}] {class}")
    }

    fn lower(
        &mut self,
        root: &mut Root,
        key: Option<Key>,
        prefix: &str,
        nodes: &[ui::Node],
        scale: f64,
        is_icon: bool,
    ) -> Vec<Element> {
        let (images, out) = (&mut self.images, &self.out);
        let mut image = |data: &str, is_svg: bool, (width, height): (f64, f64)| {
            let mut hasher = DefaultHasher::new();
            (data, is_svg, width.to_bits(), height.to_bits()).hash(&mut hasher);
            let hash = hasher.finish();
            if let hash_map::Entry::Vacant(place) = images.entry(hash) {
                // Twice as large, for screens with a higher resolution
                let size = (width.max(height) * 2.0).ceil().clamp(8.0, 1200.0) as u32;
                let picture = match is_svg {
                    true => icons::drawing(data, size),
                    false => byo_kit::widgets::decode(data, size),
                };
                place.insert(out.lock().upload(&picture?));
            }
            images.get(&hash).map(|i| i.prop("background-image"))
        };
        let mut lower = Lower {
            prefix,
            now: self.now,
            base: root.base,
            scale,
            is_dark: root.is_dark,
            is_icon,
            image: &mut image,
            does: HashMap::new(),
            next: root.next,
        };
        let elements = lower.nodes(nodes);
        root.next = lower.next;
        let does = lower.does.into_iter();
        root.does
            .extend(does.map(|(id, does)| (id, (key.clone(), does))));
        elements
    }

    fn board(&mut self, root: &mut Root, place: &str) -> Vec<Element> {
        let name = root.id();
        let all: Vec<Placed> = self
            .kept
            .widget
            .iter()
            .filter(|w| w.place == place)
            .cloned()
            .collect();
        let sizes: Vec<Size> = all
            .iter()
            .map(|w| Size::of(&w.size).unwrap_or_default())
            .collect();
        let places = board::places(&sizes, root.width);
        let height = places.iter().map(|r| r.y + r.height).fold(0.0, f64::max);
        let mut tiles = Vec::new();
        let mut next: Option<i64> = None;
        for ((placed, size), rect) in all.iter().zip(&sizes).zip(&places) {
            root.next = None;
            let frame = self.frame(root, placed, *size);
            next = [next, root.next].into_iter().flatten().min();
            let editing = root.editing.as_ref();
            tiles.push(board::tile(
                &name,
                placed,
                &self.manifests,
                *rect,
                editing,
                frame,
            ));
        }
        root.next = next;
        // What is dragged is in front of the others.
        if let Some(dragged) = root.editing.as_ref().and_then(|e| e.dragged.as_ref()) {
            let id = format!("{name}-t-{}", dragged.id);
            tiles.sort_by_key(|t| t.id == id);
        }
        let mut grid = board::view(format!("{name}-grid"), "relative w-full shrink-0", tiles);
        grid.props.push(val("height", height.to_string()));
        let mut elements = vec![grid];
        elements.extend(board::below(
            &name,
            &self.manifests,
            root.editing.as_ref(),
            all.is_empty(),
        ));
        elements
    }

    /// A widget on a board, with its background
    fn frame(&mut self, root: &mut Root, placed: &Placed, size: Size) -> Element {
        let id = format!("{}-f-{}", root.id(), placed.id);
        let key = Key::Placed(placed.id.clone());
        let known = self.known.get(&key);
        let entry = known.and_then(|k| k.timeline.now(self.now)).cloned();
        let has_failed = known.is_some_and(|k| k.failed > 0);
        root.next = known.and_then(|k| k.timeline.next(self.now));
        let class = frame_class(size);
        let Some(entry) = entry else {
            let widget = self.manifests.widget(&placed.kind).map(|(_, w)| w);
            let (title, sign) = widget.map_or((&*placed.kind, ""), |w| {
                (manifest::TEXTS.of(&w.name), &*w.icon)
            });
            let trouble = match (widget.is_some(), has_failed) {
                (false, _) => tr!("Not Available"),
                (_, true) => tr!("No Data"),
                _ => "",
            };
            let inside = vec![
                board::icon(format!("{id}-icon"), sign, 24, "text-fg-faint"),
                board::text(
                    format!("{id}-name"),
                    title,
                    "text-xs font-medium text-fg-muted",
                ),
                board::text(format!("{id}-trouble"), trouble, "text-xs text-fg-faint"),
            ];
            let class = format!("{class} items-center justify-center gap-1");
            return board::view(id, class, inside);
        };
        let prefix = format!("{}-{}-", root.id(), placed.id);
        let inside = self.lower(root, Some(key.clone()), &prefix, &entry.nodes, 1.0, false);
        let mut frame = board::view(id.clone(), format!("{class} {}", entry.class), inside);
        frame.props.extend(cut(&entry.class));
        if !entry.open.is_empty() {
            frame.props.push(val("events", "click"));
            root.does.insert(id, (Some(key), Does::Open(entry.open)));
        }
        frame
    }

    /// Those that are nowhere any more
    fn forget_images(&mut self) {
        if self.images.is_empty() {
            return;
        }
        let used: HashSet<String> = self.roots.values().flat_map(|r| r.drawn.images()).collect();
        let is_used = |image: &Image| {
            let prop = image.prop("i");
            get(std::slice::from_ref(&prop), "i").is_some_and(|i| used.contains(i))
        };
        let old: Vec<Image> = self
            .images
            .extract_if(|_, i| !is_used(i))
            .map(|(_, i)| i)
            .collect();
        for image in old {
            self.out.lock().forget(image);
        }
    }

    // -- What people do -----------------------------------------------------------------------

    /// Returns whether it was for us, and whether the pointer should stay with it.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> (bool, bool) {
        if kind == "change" && id == "live-icons" {
            self.has_live_icons = get(props, "value") != Some("false");
            self.follow_icons();
            return (true, false);
        }
        if let Some(item) = id.strip_prefix("pop-") {
            if kind == "activate" {
                self.chosen(item, props);
            }
            return (true, false);
        }
        if id == "menu" && kind == "close" {
            self.menu = None;
            self.out.page(|page| page.remove("popup", "menu"));
            return (true, false);
        }
        let number = id
            .strip_prefix('b')
            .map(|i| i.split('-').next().unwrap_or_default());
        let number = number.and_then(|n| n.parse::<u64>().ok());
        let root = self.roots.iter().find(|(_, r)| Some(r.number) == number);
        let Some((root, name)) = root.map(|(id, r)| (id.clone(), r.id())) else {
            return (false, false);
        };
        if kind == "resize" && id == name {
            return (self.resized(&root, props), false);
        }
        let rest = id[name.len()..].trim_start_matches('-').to_owned();
        if let Some(result) = self.board_event(&root, kind, &rest, props) {
            return result;
        }
        let is_press = matches!(kind, "click" | "press" | "change");
        let does = self.roots[&root].does.get(id).filter(|_| is_press).cloned();
        match does {
            Some((key, does)) => {
                self.does(&root, id, key.as_ref(), does, props);
                (true, false)
            }
            None => (false, false),
        }
    }

    fn resized(&mut self, root: &str, props: &[Prop]) -> bool {
        let width = byo_kit::props::number(props, "width").filter(|w| *w >= 80.0);
        let Some(width) = width else {
            return true;
        };
        let now = self.now;
        if let Some(root) = self.roots.get_mut(root)
            && (root.width - width).abs() >= 1.0
        {
            root.width = width;
            // What is drawn in it was made for another size.
            if let Shows::Board(place) = &root.shows {
                let of = self.kept.widget.iter().filter(|w| w.place == *place);
                for key in of.map(|w| Key::Placed(w.id.clone())) {
                    self.known.entry(key).or_default().reload = Some(now);
                }
            }
        }
        self.changed.insert(root.to_owned());
        true
    }

    fn does(&mut self, root: &str, id: &str, key: Option<&Key>, does: Does, props: &[Prop]) {
        let (action, mut value) = match does {
            Does::Open(address) => return self.open(&address, props),
            Does::Action { action, value } => (action, value),
        };
        // What a control says now counts.
        if let Some(own) = get(props, "checked").or(get(props, "value")) {
            own.clone_into(&mut value);
        }
        let mut more = vec![val("action", action), val("value", value)];
        more.extend(get(props, "seat").map(|s| val("seat", s)));
        if let Some(key) = key {
            self.tell(key, "press", more);
            // All of the same kind can look different now.
            if let Some(kind) = self.kind_of(key) {
                let same: Vec<Key> = self
                    .known
                    .keys()
                    .filter(|k| self.kind_of(k).as_ref() == Some(&kind))
                    .cloned()
                    .collect();
                same.iter().for_each(|k| self.want(k));
            }
            return;
        }
        let Shows::View(Source::Of(of, part)) = &self.roots[root].shows else {
            return;
        };
        more.push(val("part", &**part));
        let (of, name) = (of.clone(), self.roots[root].id());
        more.push(val("id", id[name.len()..].trim_start_matches('-')));
        self.events += 1;
        let seq = self.events;
        self.out.batch(|em| em.event("press", seq, &of, &more));
    }

    /// Open a file, an address or an app.
    fn open(&mut self, address: &str, by: &[Prop]) {
        let mut props = opening::asked_by(by);
        let seq = self.request();
        if let Some(app) = address.strip_prefix("app:") {
            let all = self.tree.objects_of_type("application");
            let app = all
                .iter()
                .find(|a| local(&a.id) == app)
                .map(|a| a.id.clone());
            match app {
                Some(app) => self.out.batch(|em| em.request("launch", seq, &app, &props)),
                None => tracing::warn!("there is no {address}"),
            }
            return;
        }
        let name = if address.starts_with('/') {
            "paths"
        } else {
            "url"
        };
        props.push(val(name, address));
        self.out
            .batch(|em| em.request("open", seq, "apps:opener", &props));
    }

    /// What is only possible on a board
    fn board_event(
        &mut self,
        root: &str,
        kind: &str,
        rest: &str,
        props: &[Prop],
    ) -> Option<(bool, bool)> {
        let Shows::Board(place) = self.roots[root].shows.clone() else {
            return None;
        };
        let done = Some((true, false));
        let is_press = matches!(kind, "click" | "press");
        let shown = self.roots.get_mut(root)?;
        if is_press {
            match rest {
                "edit" => {
                    shown.editing = Some(Editing {
                        has_gallery: !self.kept.widget.iter().any(|w| w.place == place),
                        dragged: None,
                    })
                }
                "done" => shown.editing = None,
                "add" => {
                    if let Some(editing) = &mut shown.editing {
                        editing.has_gallery = true;
                    }
                }
                _ => {
                    let new = rest.strip_prefix("new-").and_then(board::kind_of_row);
                    let part = |name: &str| rest.strip_prefix(name).map(str::to_owned);
                    if let Some(kind) = new {
                        self.add(&kind, &place, None);
                    } else if let Some(id) = part("remove-") {
                        self.remove(&id);
                    } else if let Some(id) = part("size-") {
                        self.next_size(&id);
                    } else {
                        let id = part("settings-")?;
                        self.settings(&id, props);
                    }
                }
            }
            self.changed.insert(root.to_owned());
            return done;
        }
        if let Some(id) = rest.strip_prefix("t-") {
            if kind == "pointerdown" && get(props, "button") == Some("2") {
                self.open_menu(root, id, props);
                return done;
            }
            return None;
        }
        let id = rest.strip_prefix("grip-")?;
        self.drag(root, &place, id, kind, props)
    }

    fn drag(
        &mut self,
        root: &str,
        place: &str,
        id: &str,
        kind: &str,
        props: &[Prop],
    ) -> Option<(bool, bool)> {
        let at = |name| byo_kit::props::number(props, name);
        let pointer = at("client-x").zip(at("client-y"));
        let all: Vec<Placed> = self
            .kept
            .widget
            .iter()
            .filter(|w| w.place == place)
            .cloned()
            .collect();
        let sizes: Vec<Size> = all
            .iter()
            .map(|w| Size::of(&w.size).unwrap_or_default())
            .collect();
        let shown = self.roots.get_mut(root)?;
        let places = board::places(&sizes, shown.width);
        let index = all.iter().position(|w| w.id == id)?;
        let editing = shown.editing.as_mut()?;
        match kind {
            "pointerdown" => {
                let is_second = get(props, "button").is_some_and(|b| b != "0");
                let pressed = pointer.filter(|_| !is_second)?;
                editing.dragged = Some(Dragged {
                    id: id.to_owned(),
                    from: places[index],
                    pressed,
                    by: (0.0, 0.0),
                });
                self.changed.insert(root.to_owned());
                return Some((true, true));
            }
            "pointermove" => {
                let dragged = editing.dragged.as_mut()?;
                let (x, y) = pointer?;
                dragged.by = (x - dragged.pressed.0, y - dragged.pressed.1);
                let target = board::nearest(&places, dragged.now());
                if target != index {
                    self.move_to(id, &all[target].id);
                }
            }
            "pointerup" | "pointercancel" => {
                editing.dragged = None;
                self.store.keep(&self.kept);
            }
            _ => return None,
        }
        self.changed.insert(root.to_owned());
        Some((true, false))
    }

    /// Put a widget where another one is, which makes space for it.
    fn move_to(&mut self, id: &str, target: &str) {
        let index = |id: &str| self.kept.widget.iter().position(|w| w.id == id);
        let (Some(from), Some(to)) = (index(id), index(target)) else {
            return;
        };
        let widget = self.kept.widget.remove(from);
        self.kept.widget.insert(to, widget);
    }

    fn remove(&mut self, id: &str) {
        let key = Key::Placed(id.to_owned());
        self.redraw(&key);
        self.kept.widget.retain(|w| w.id != id);
        self.known.remove(&key);
        self.store.forget(&key.name());
        self.store.keep(&self.kept);
    }

    fn next_size(&mut self, id: &str) {
        let Some(placed) = self.placed(id) else {
            return;
        };
        let size = Size::of(&placed.size).unwrap_or_default();
        if let Some(size) = self
            .manifests
            .widget(&placed.kind)
            .map(|(_, w)| w.next_size(size))
        {
            self.set_size(id, size);
        }
    }

    fn set_size(&mut self, id: &str, size: Size) {
        if let Some(placed) = self.kept.widget.iter_mut().find(|w| w.id == id) {
            size.name().clone_into(&mut placed.size);
            self.store.keep(&self.kept);
            let key = Key::Placed(id.to_owned());
            self.want(&key);
            self.redraw(&key);
        }
    }

    /// Have the provider open its dialog.
    fn settings(&mut self, id: &str, props: &[Prop]) {
        let key = Key::Placed(id.to_owned());
        let widget = self.placed(id).and_then(|p| self.manifests.widget(&p.kind));
        let Some(title) = widget.map(|(_, w)| manifest::TEXTS.of(&w.name).to_owned()) else {
            return;
        };
        let mut more = vec![val("title", title)];
        more.extend(opening::asked_by(props));
        self.tell(&key, "settings", more);
    }

    fn open_menu(&mut self, root: &str, id: &str, props: &[Prop]) {
        let Some(placed) = self.placed(id) else {
            return;
        };
        let known = self.manifests.widget(&placed.kind).map(|(_, w)| w);
        let size = Size::of(&placed.size);
        self.out.page(|page| {
            context::open_with("menu", props, page, |page| {
                if let Some(widget) = known.filter(|w| w.settings) {
                    let label = tr!("Edit “{name}”…", name = manifest::TEXTS.of(&widget.name));
                    page.put("menu-item", "pop-settings", &[val("label", label)]);
                    page.put("menu-item", "pop-line", &[val("type", "separator")]);
                }
                let mut sizes = known.map(|w| w.sizes()).unwrap_or_default();
                sizes.sort();
                if sizes.len() > 1 {
                    for one in sizes {
                        let label = one.label();
                        let mut item = vec![val("label", label), val("type", "radio")];
                        item.extend((Some(one) == size).then(|| flag("checked")));
                        page.put("menu-item", &format!("pop-size-{}", one.name()), &item);
                    }
                    page.put("menu-item", "pop-line2", &[val("type", "separator")]);
                }
                page.put(
                    "menu-item",
                    "pop-remove",
                    &[val("label", tr!("Remove Widget"))],
                );
                page.put(
                    "menu-item",
                    "pop-edit",
                    &[val("label", tr!("Edit Widgets"))],
                );
            });
        });
        self.menu = Some((root.to_owned(), id.to_owned()));
    }

    fn chosen(&mut self, item: &str, props: &[Prop]) {
        let Some((root, id)) = self.menu.clone() else {
            return;
        };
        match item {
            "settings" => self.settings(&id, props),
            "remove" => self.remove(&id),
            "edit" => {
                if let Some(shown) = self.roots.get_mut(&root) {
                    shown.editing = Some(Editing::default());
                }
            }
            _ => {
                if let Some(size) = item.strip_prefix("size-").and_then(Size::of) {
                    self.set_size(&id, size);
                }
            }
        }
        self.changed.insert(root);
    }

    // -- Time ---------------------------------------------------------------------------------

    /// What people see now
    fn visible(&self) -> HashSet<Key> {
        let mut seen = HashSet::new();
        for root in self.roots.values().filter(|r| !r.is_hidden) {
            match &root.shows {
                Shows::View(Source::Key(key)) => drop(seen.insert(key.clone())),
                Shows::View(Source::Of(..)) => {}
                Shows::Board(place) => {
                    let of = self.kept.widget.iter().filter(|w| w.place == *place);
                    seen.extend(of.map(|w| Key::Placed(w.id.clone())));
                }
            }
        }
        seen
    }

    /// Tell providers that may know it what has come and gone.
    fn watch(&mut self) {
        let seen = self.visible();
        if seen == self.seen {
            return;
        }
        let old = std::mem::replace(&mut self.seen, seen);
        let come: Vec<Key> = self.seen.difference(&old).cloned().collect();
        let gone: Vec<Key> = old.difference(&self.seen).cloned().collect();
        for (keys, event) in [(come, "appear"), (gone, "disappear")] {
            for key in keys.iter().filter(|k| matches!(k, Key::Placed(_))) {
                let Some((name, _)) = self.kind_of(key) else {
                    continue;
                };
                if !self.may_watch(&name) {
                    continue;
                }
                let is_there = self
                    .providers
                    .get(&name)
                    .is_some_and(|p| p.object.is_some());
                if is_there {
                    self.tell(key, event, Vec::new());
                }
                // So that it is right at once
                let known = self.known.get(key);
                if event == "appear" && known.is_some_and(|k| k.got + 5 < self.now) {
                    self.want(key);
                }
            }
        }
    }

    /// Do what is due. Returns when there is something to do again.
    fn wake(&mut self, now: i64) -> i64 {
        self.now = now;
        self.watch();
        // Somebody doesn't answer.
        let is_late = |k: &Known| k.asked.is_some() && k.tried + PATIENCE <= now;
        let late: Vec<Key> = self
            .known
            .iter()
            .filter(|(_, k)| is_late(k))
            .map(|(k, _)| k.clone())
            .collect();
        late.iter().for_each(|k| self.failed(k));
        let is_late =
            |p: &Provider| p.object.is_none() && p.start.is_some() && p.started + PATIENCE <= now;
        let late: Vec<String> = self
            .providers
            .iter()
            .filter(|(_, p)| is_late(p))
            .map(|(n, _)| n.clone())
            .collect();
        for name in late {
            tracing::warn!("the widgets “{name}” have started, but don't say anything");
            let process = self.providers.remove(&name).and_then(|p| p.process);
            self.end(process);
            self.nothing_from(&name);
        }

        let mut next = now + LONGEST;
        let keys: Vec<Key> = self.known.keys().cloned().collect();
        for key in &keys {
            match self.due(key) {
                Some(at) if at <= now => {
                    self.ask(key);
                    next = next.min(now + 1);
                }
                Some(at) => next = next.min(at),
                None => {}
            }
        }

        // Those with nothing to do
        let idle = self.providers.iter().filter(|(name, p)| {
            p.object.is_some() && p.process.is_some() && !self.is_busy(name, p)
        });
        let idle: Vec<String> = idle.map(|(name, _)| name.clone()).collect();
        for name in idle {
            let process = self.providers.remove(&name).and_then(|p| p.process);
            self.end(process);
        }
        if self.providers.values().any(|p| p.process.is_some()) {
            next = next.min(now + IDLE / 2);
        }

        let due = self
            .roots
            .iter()
            .filter(|(_, r)| !r.is_hidden && r.next.is_some_and(|n| n <= now));
        let due: Vec<String> = due.map(|(id, _)| id.clone()).collect();
        self.changed.extend(due);
        self.flush();
        next = next.min(self.show_badges().unwrap_or(next));
        let shown = self
            .roots
            .values()
            .filter(|r| !r.is_hidden)
            .filter_map(|r| r.next);
        shown.fold(next, i64::min).max(now + 1)
    }

    fn end(&mut self, process: Option<String>) {
        if let Some(process) = process {
            let seq = self.request();
            // Without `process`, everything would end.
            let props = [val("process", process)];
            self.out
                .batch(|em| em.request("end", seq, "orchestrator:session", &props));
        }
    }

    /// There are other files with widgets.
    fn reread(&mut self, manifests: Manifests) {
        self.manifests = manifests;
        self.follow_icons();
        self.follow_badges();
        self.changed.extend(self.roots.keys().cloned());
    }
}

/// The classes of the view around everything
fn outside(root: &Root) -> String {
    match (&root.shows, root.size) {
        (Shows::Board(_), _) => format!("w-full flex-col gap-3 {}", root.class),
        (_, Some(size)) => format!(
            "relative w-[{size}px] h-[{size}px] shrink-0 flex-row items-center justify-center {}",
            root.class
        ),
        _ => root.class.clone(),
    }
}

enum Input {
    Commands(Vec<Command>),
    Changed,
    End,
}

/// Says what is wrong with what a provider draws, for tests of providers. The daemon itself only leaves out what it doesn't know.
pub fn check(text: &str) -> Result<(), String> {
    ui::check(text)
}

/// Until the input ends
pub fn run(io: Io, _args: Vec<String>) -> i32 {
    let (tell, heard) = mpsc::channel();
    let folders = manifest::folders();
    let changed = tell.clone();
    let mut watch = Watch::new(move |_| drop(changed.send(Input::Changed)));
    if let Some(watch) = &mut watch {
        folders
            .iter()
            .filter(|f| f.is_dir())
            .for_each(|f| watch.folder(f));
    }
    let input = io.input;
    std::thread::spawn(move || {
        byo_kit::input::read_from(input, |commands| drop(tell.send(Input::Commands(commands))));
        drop(tell.send(Input::End));
    });
    let out = SharedOut::new(io.output);
    let mut widgets = Widgets::new(out, Store::new(), Manifests::read(&folders), now());
    loop {
        let next = widgets.wake(now());
        // A bit after the second begins, so that clocks show the new one
        let time = jiff::Timestamp::now().as_millisecond();
        let wait = (next * 1000 + 5 - time).clamp(1, LONGEST * 1000);
        match heard.recv_timeout(Duration::from_millis(wait as u64)) {
            Ok(Input::Commands(commands)) => {
                widgets.now = now();
                widgets.commands(commands);
                // All that has come at once is drawn once.
                while let Ok(more) = heard.try_recv() {
                    match more {
                        Input::Commands(commands) => widgets.commands(commands),
                        Input::Changed => widgets.reread(Manifests::read(&folders)),
                        Input::End => return 0,
                    }
                }
            }
            Ok(Input::Changed) => widgets.reread(Manifests::read(&folders)),
            Err(RecvTimeoutError::Timeout) => {}
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => return 0,
        }
    }
}

#[cfg(test)]
mod tests;

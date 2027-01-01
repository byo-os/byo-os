//! For programs that have widgets, icons that change, and so on. See `services/widgets/WIDGETS.md`.
//!
//! ```no_run
//! use byo::pipes::Io;
//! use byo::tree::ObjectTree;
//! use byo_kit::page::Page;
//! use byo_kit::widgets::{self, Ask, Draw, Provider, Timeline};
//!
//! struct Hello;
//!
//! impl Provider for Hello {
//!     fn draw(&mut self, ask: &Ask, _: &ObjectTree, _: &widgets::Answers) -> Timeline {
//!         Timeline::new().at(ask.now, "", |page: &mut Page| {
//!             page.time("now", "%H:%M", "text-3xl font-bold text-fg");
//!         })
//!     }
//! }
//!
//! fn run(io: Io, _: Vec<String>) -> i32 {
//!     widgets::run(io, "hello", Hello)
//! }
//! ```

use crate::{tr, trc};
use std::collections::{BTreeMap, HashMap};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use byo::pipes::Io;
use byo::tree::{ObjectTree, PropValue};
use byo::{Command, Prop};

use crate::dialog::{Actions, Dialog};
use crate::out::{SharedOut, flag, val};
use crate::page::{Page, sheet};
use crate::props::{get, has};

/// Several things often change at once, and widgets are only drawn once for all of them.
const PAUSE: Duration = Duration::from_millis(200);

/// Someone who should have answered is taken to have nothing to say.
const PATIENCE: Duration = Duration::from_secs(5);

/// How large a widget is, in cells of a board with four columns
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum Size {
    /// 2 × 1
    Mini,
    /// 2 × 2
    #[default]
    Small,
    /// 4 × 2
    Medium,
    /// 4 × 4
    Large,
}

impl Size {
    pub const ALL: [Self; 4] = [Self::Mini, Self::Small, Self::Medium, Self::Large];

    pub fn name(self) -> &'static str {
        match self {
            Self::Mini => "mini",
            Self::Small => "small",
            Self::Medium => "medium",
            Self::Large => "large",
        }
    }

    /// For people
    pub fn label(self) -> &'static str {
        match self {
            Self::Mini => trc!("size", "Mini"),
            Self::Small => trc!("size", "Small"),
            Self::Medium => trc!("size", "Medium"),
            Self::Large => trc!("size", "Large"),
        }
    }

    pub fn of(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }

    /// Columns and rows
    pub fn cells(self) -> (usize, usize) {
        match self {
            Self::Mini => (2, 1),
            Self::Small => (2, 2),
            Self::Medium => (4, 2),
            Self::Large => (4, 4),
        }
    }
}

/// What someone has chosen for one widget. Only its provider knows what that means.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config(BTreeMap<String, String>);

impl Config {
    /// A line with `key=value` for each
    pub fn read(text: &str) -> Self {
        let pairs = text.lines().filter_map(|l| l.split_once('='));
        Self(pairs.map(|(k, v)| (k.to_owned(), v.to_owned())).collect())
    }

    pub fn text(&self) -> String {
        let lines = self.0.iter().map(|(key, value)| format!("{key}={value}"));
        lines.collect::<Vec<_>>().join("\n")
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }

    /// What it is, or what it is without anyone having chosen something
    pub fn or<'a>(&'a self, key: &str, usual: &'a str) -> &'a str {
        self.get(key).unwrap_or(usual)
    }

    pub fn is(&self, key: &str, usual: bool) -> bool {
        self.get(key).map_or(usual, |v| v == "true")
    }

    pub fn set(&mut self, key: &str, value: &str) {
        let value = value.replace(['\n', '\r'], " ");
        self.0.insert(key.to_owned(), value);
    }
}

/// A widget that has to be drawn, or that someone has done something with
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ask {
    /// Which of the widgets of the provider it is
    pub kind: String,
    /// This one of them, as there can be several with other settings
    pub id: String,
    pub size: Size,
    pub width: f64,
    pub height: f64,
    /// It is the icon of an app, 128 × 128 and with nothing around it.
    pub is_icon: bool,
    /// Someone sees it now. Only providers with a `widget-watcher` know that.
    pub is_visible: bool,
    pub config: Config,
    /// In seconds since 1970
    pub now: i64,
}

impl Ask {
    fn read(props: &[Prop], now: i64) -> Self {
        let text = |name| get(props, name).unwrap_or_default().to_owned();
        let number = |name| crate::props::number(props, name).unwrap_or_default();
        Self {
            kind: text("kind"),
            id: text("id"),
            size: Size::of(&text("size")).unwrap_or_default(),
            width: number("width"),
            height: number("height"),
            is_icon: text("size") == "icon",
            is_visible: has(props, "visible"),
            config: Config::read(&text("config")),
            now,
        }
    }

    /// The time here
    pub fn time(&self) -> jiff::Zoned {
        let time = jiff::Timestamp::from_second(self.now).unwrap_or_default();
        time.to_zoned(jiff::tz::TimeZone::system())
    }

    pub fn is(&self, size: Size) -> bool {
        !self.is_icon && self.size == size
    }
}

/// What someone has done in a widget
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Press {
    /// The `action` of what was pressed
    pub action: String,
    /// What a control says now, or the `value` of what was pressed
    pub value: String,
    pub seat: String,
}

/// A question for someone else, to draw a widget with what they say
#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    pub target: String,
    pub kind: &'static str,
    pub props: Vec<Prop>,
}

impl Question {
    pub fn new(kind: &'static str, target: impl Into<String>, props: Vec<Prop>) -> Self {
        Self {
            target: target.into(),
            kind,
            props,
        }
    }
}

/// What others have said, in the order of the questions. It is empty if they haven't.
pub type Answers = Vec<Vec<Prop>>;

/// What a widget shows now and later, without the provider having to run
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Timeline {
    entries: Vec<(i64, Vec<Prop>, Vec<u8>)>,
    reload: Option<i64>,
}

impl Timeline {
    pub fn new() -> Self {
        Self::default()
    }

    /// From then on, there is what `f` draws. `class` is for all of the widget, such as its background.
    pub fn at(mut self, time: i64, class: &str, f: impl FnOnce(&mut Page)) -> Self {
        let mut page = Page::new(());
        f(&mut page);
        let props = vec![val("at", time.to_string()), val("class", class)];
        self.entries.push((time, props, page.commands));
        self
    }

    /// For the icon of an app: show one that there is already from then on, such as `sf:cloud.fill`. It looks like that of any
    /// other app, in the theme and the shape that people have chosen, with `background` behind it if they are on tiles. What `f`
    /// draws is only there if nobody has an icon by these names.
    pub fn icon(
        self,
        time: i64,
        names: &str,
        background: &str,
        class: &str,
        f: impl FnOnce(&mut Page),
    ) -> Self {
        let mut all = self.at(time, class, f);
        if let Some((_, props, _)) = all.entries.last_mut() {
            props.push(val("name", names));
            if !background.is_empty() {
                props.push(val("background", background));
            }
        }
        all
    }

    /// For the badge of an app: so much is new in it from then on, which can be said ahead of time.
    pub fn badge(mut self, time: i64, count: usize) -> Self {
        let props = vec![val("at", time.to_string()), val("badge", count.to_string())];
        self.entries.push((time, props, Vec::new()));
        self
    }

    /// Ask again then, in seconds since 1970. If nothing is said, that is up to the daemon.
    pub fn reload(mut self, time: i64) -> Self {
        self.reload = Some(time);
        self
    }

    /// As it is sent
    pub fn props(&self) -> Vec<Prop> {
        let mut props = vec![val("entries", self.entries())];
        props.extend(self.reload.map(|r| val("reload", r.to_string())));
        props
    }

    pub fn entries(&self) -> String {
        let mut all = Vec::new();
        for (i, (_, props, commands)) in self.entries.iter().enumerate() {
            let mut page = Page::new(());
            page.put_with("entry", &format!("e{i}"), props, |page| {
                page.commands.extend(commands);
            });
            all.extend(page.commands);
        }
        String::from_utf8_lossy(&all).into_owned()
    }
}

/// A program with widgets
pub trait Provider {
    /// It begins, such as with `#observe` and other objects that it needs. What others have is known before the first widget
    /// is asked for.
    fn start(&mut self, _out: &SharedOut) {}

    /// What has to be known for a widget that others have to be asked for
    fn questions(&mut self, _ask: &Ask, _tree: &ObjectTree) -> Vec<Question> {
        Vec::new()
    }

    fn draw(&mut self, ask: &Ask, tree: &ObjectTree, answers: &Answers) -> Timeline;

    /// Someone has pressed something. All widgets of this kind are drawn again after that.
    fn press(&mut self, _ask: &Ask, _press: &Press, _tree: &ObjectTree, _out: &SharedOut) {}

    /// Something else was said. Returns whether the widgets may look different now.
    fn hear(&mut self, command: &Command, _out: &SharedOut) -> bool {
        matches!(
            command,
            Command::Upsert { .. } | Command::Patch { .. } | Command::Destroy { .. }
        )
    }

    /// When [`Provider::wake`] should be called
    fn next(&self) -> Option<Instant> {
        None
    }

    /// Returns whether the widgets may look different now.
    fn wake(&mut self, _out: &SharedOut) -> bool {
        false
    }

    /// What is in the dialog with the settings of a widget. It can be anything.
    fn settings(&mut self, _ask: &Ask, _tree: &ObjectTree, _page: &mut Page) {}

    /// Something in there was changed or pressed. `id` and what comes with the event are as in `settings`. By default,
    /// what a control says is set for its ID. If the dialog has to be drawn again after that, return `true`.
    fn set(&mut self, config: &mut Config, id: &str, props: &[Prop]) -> bool {
        let value = ["value", "checked", "text"];
        if let Some(value) = value.into_iter().find_map(|n| get(props, n)) {
            config.set(id, value);
        }
        false
    }
}

/// What is special in widgets, for [`Page`]
pub trait Draw {
    /// The time now, as in `strftime`. It goes on by itself.
    fn time(&mut self, id: &str, format: &str, class: &str);
    /// The same with more props, such as `zone`, or `until` or `since` instead of a format
    fn time_with(&mut self, id: &str, props: &[Prop], class: &str);
    /// A view that turns once in `period` seconds, such as the hand of a clock
    fn dial(&mut self, id: &str, period: u32, class: &str, inside: impl FnOnce(&mut Page));
    /// A view that gets wider from one time to another
    fn gauge(&mut self, id: &str, since: i64, until: i64, class: &str);
    /// A drawing, as large as in `class`
    fn picture(&mut self, id: &str, svg: &str, size: (f64, f64), class: &str);
    /// Something that `press` is called for, with this action and value
    fn action(
        &mut self,
        id: &str,
        action: (&str, &str),
        class: &str,
        inside: impl FnOnce(&mut Page),
    );
    /// Something that opens a file, an address or, with `app:byo-notes`, an app. The provider doesn't have to run for that.
    fn link(&mut self, id: &str, address: &str, class: &str, inside: impl FnOnce(&mut Page));
    fn symbol(&mut self, id: &str, name: &str, size: u32, class: &str);
}

impl Draw for Page {
    fn time(&mut self, id: &str, format: &str, class: &str) {
        self.time_with(id, &[val("format", format)], class);
    }

    fn time_with(&mut self, id: &str, props: &[Prop], class: &str) {
        let mut all = props.to_vec();
        all.push(val("class", class));
        self.put("time", id, &all);
    }

    fn dial(&mut self, id: &str, period: u32, class: &str, inside: impl FnOnce(&mut Page)) {
        let props = [val("period", period.to_string()), val("class", class)];
        self.put_with("dial", id, &props, inside);
    }

    fn gauge(&mut self, id: &str, since: i64, until: i64, class: &str) {
        let props = [
            val("since", since.to_string()),
            val("until", until.to_string()),
            val("class", class),
        ];
        self.put("gauge", id, &props);
    }

    fn picture(&mut self, id: &str, svg: &str, (width, height): (f64, f64), class: &str) {
        let props = [
            val("svg", svg),
            val("width", width.to_string()),
            val("height", height.to_string()),
            val("class", class),
        ];
        self.put("picture", id, &props);
    }

    fn action(
        &mut self,
        id: &str,
        (action, value): (&str, &str),
        class: &str,
        inside: impl FnOnce(&mut Page),
    ) {
        let props = [
            val("action", action),
            val("value", value),
            val("class", class),
        ];
        self.put_with("view", id, &props, inside);
    }

    fn link(&mut self, id: &str, address: &str, class: &str, inside: impl FnOnce(&mut Page)) {
        let props = [val("open", address), val("class", class)];
        self.put_with("view", id, &props, inside);
    }

    fn symbol(&mut self, id: &str, name: &str, size: u32, class: &str) {
        let props = [
            val("name", name),
            val("size", size.to_string()),
            val("class", class),
        ];
        self.put("icon", id, &props);
    }
}

/// A widget that waits for what others say
struct Waiting {
    ask: Ask,
    since: Instant,
    left: usize,
    answers: Answers,
}

/// A dialog with settings
struct Open {
    ask: Ask,
    window: String,
    title: String,
}

struct Running<P> {
    out: SharedOut,
    provider: P,
    tree: ObjectTree,
    /// By the number of `?timeline`
    waiting: HashMap<u64, Waiting>,
    /// What was asked, for which `?timeline`, and which of its questions it is
    asked: HashMap<(String, u64), (u64, usize)>,
    requests: u64,
    open: Option<Open>,
    changed: Option<Instant>,
    /// What the daemon knows it by
    name: String,
    /// How often something has changed
    version: u64,
    now: fn() -> i64,
}

fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

/// The buttons of the dialog with settings
fn done() -> Actions {
    Actions::new().confirm("settings-done", tr!("Done"))
}

impl<P: Provider> Running<P> {
    fn new(out: SharedOut, name: &str, provider: P) -> Self {
        let mut this = Self {
            out,
            provider,
            tree: ObjectTree::new(),
            waiting: HashMap::new(),
            asked: HashMap::new(),
            requests: 0,
            open: None,
            changed: None,
            name: name.to_owned(),
            version: 0,
            now,
        };
        this.provider.start(&this.out);
        // It comes after what was observed, so the daemon only asks once that is known.
        this.say();
        this
    }

    fn say(&self) {
        let props = [
            val("name", &*self.name),
            val("version", self.version.to_string()),
        ];
        self.out
            .page(|page| page.put("widget-provider", "provider", &props));
    }

    fn commands(&mut self, commands: Vec<Command>) {
        self.tree.apply(&commands, str::to_owned, |_, _| ());
        for command in commands {
            self.command(command);
        }
    }

    fn command(&mut self, command: Command) {
        match &command {
            Command::Request {
                kind, seq, props, ..
            } => match kind.as_str() {
                "timeline" => self.ask(*seq, Ask::read(props, (self.now)())),
                other => {
                    let error = [val("error", "unhandled")];
                    self.out.batch(|em| em.response(other, *seq, &error));
                }
            },
            Command::Response {
                kind, seq, props, ..
            } => match self.asked.remove(&(kind.as_str().to_owned(), *seq)) {
                Some((widget, number)) => self.answered(widget, number, props.clone()),
                None => self.hear(&command),
            },
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let id = crate::objects::local(id).to_owned();
                let is_handled = self.event(kind.as_str(), &id, props);
                if !is_handled {
                    self.hear(&command);
                }
                let handled = [val("handled", is_handled.to_string())];
                self.out
                    .batch(|em| em.ack(kind.as_str(), *seq, handled.as_slice()));
            }
            Command::Upsert { .. } | Command::Patch { .. } | Command::Destroy { .. } => {
                self.hear(&command);
            }
            _ => {}
        }
    }

    fn hear(&mut self, command: &Command) {
        if self.provider.hear(command, &self.out) {
            self.changed.get_or_insert_with(Instant::now);
        }
    }

    fn ask(&mut self, seq: u64, ask: Ask) {
        let questions = self.provider.questions(&ask, &self.tree);
        if questions.is_empty() {
            return self.draw(seq, &ask, &Vec::new());
        }
        let left = questions.len();
        for (i, question) in questions.into_iter().enumerate() {
            self.requests += 1;
            let number = self.requests;
            self.asked
                .insert((question.kind.to_owned(), number), (seq, i));
            let props = question.props.as_slice();
            self.out
                .batch(|em| em.request(question.kind, number, &question.target, props));
        }
        let waiting = Waiting {
            ask,
            since: Instant::now(),
            left,
            answers: vec![Vec::new(); left],
        };
        self.waiting.insert(seq, waiting);
    }

    fn answered(&mut self, widget: u64, number: usize, props: Vec<Prop>) {
        let Some(waiting) = self.waiting.get_mut(&widget) else {
            return;
        };
        waiting.answers[number] = props;
        waiting.left -= 1;
        if waiting.left == 0
            && let Some(waiting) = self.waiting.remove(&widget)
        {
            self.draw(widget, &waiting.ask, &waiting.answers);
        }
    }

    fn draw(&mut self, seq: u64, ask: &Ask, answers: &Answers) {
        let timeline = self.provider.draw(ask, &self.tree, answers).props();
        self.out.batch(|em| em.response("timeline", seq, &timeline));
    }

    /// Returns whether it was for one of the widgets.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let text = |name| get(props, name).unwrap_or_default();
        match (kind, id) {
            ("press", "provider") => {
                let press = Press {
                    action: text("action").to_owned(),
                    value: text("value").to_owned(),
                    seat: text("seat").to_owned(),
                };
                let ask = Ask::read(props, (self.now)());
                self.provider.press(&ask, &press, &self.tree, &self.out);
            }
            ("settings", "provider") => {
                self.close();
                let ask = Ask::read(props, (self.now)());
                let window = format!("settings-{}", ask.id);
                let open = Open {
                    ask,
                    window,
                    title: text("title").to_owned(),
                };
                self.show(&open);
                self.tell(&open.ask);
                self.open = Some(open);
            }
            ("close", id) if self.open.as_ref().is_some_and(|o| o.window == id) => self.close(),
            ("press", "settings-done") => self.close(),
            ("keydown", _) if self.open.is_some() && text("key") == "Escape" => self.close(),
            ("change" | "press" | "commit", id) => {
                let Some(mut open) = self.open.take() else {
                    return false;
                };
                if self.provider.set(&mut open.ask.config, id, props) {
                    self.show(&open);
                }
                self.tell(&open.ask);
                self.open = Some(open);
            }
            _ => return false,
        }
        true
    }

    fn show(&mut self, open: &Open) {
        let mut content = Page::new(());
        self.provider.settings(&open.ask, &self.tree, &mut content);
        let window = [
            val("title", &*open.title),
            val("width", "400"),
            flag("fixed"),
            flag("fit-height"),
        ];
        self.out.page(|page| {
            page.put_with("app-window", &open.window, &window, |page| {
                page.put_with("view", "settings-body", &sheet("keydown"), |page| {
                    Dialog::new("settings-dialog", &open.title, done()).draw(page, |page| {
                        page.commands.extend(content.commands);
                    });
                });
            });
        });
    }

    fn close(&mut self) {
        if let Some(open) = self.open.take() {
            self.out.page(|page| {
                page.remove("app-window", &open.window);
                page.remove("widget-settings", "settings");
            });
        }
    }

    /// Say what is chosen now. As long as this object is there, the daemon doesn't end this.
    fn tell(&self, ask: &Ask) {
        let props = [val("widget", &*ask.id), val("config", ask.config.text())];
        self.out
            .page(|page| page.put("widget-settings", "settings", &props));
    }

    /// When there is something to do, even if nobody says anything
    fn next(&self) -> Option<Instant> {
        let waiting = self.waiting.values().map(|w| w.since + PATIENCE).min();
        let changed = self.changed.map(|c| c + PAUSE);
        [waiting, changed, self.provider.next()]
            .into_iter()
            .flatten()
            .min()
    }

    fn wake(&mut self, now: Instant) {
        let is_late = |w: &Waiting| w.since + PATIENCE <= now;
        let late: Vec<_> = self.waiting.extract_if(|_, w| is_late(w)).collect();
        for (seq, waiting) in late {
            self.asked.retain(|_, (widget, _)| *widget != seq);
            self.draw(seq, &waiting.ask, &waiting.answers);
        }
        if self.provider.next().is_some_and(|n| n <= now) && self.provider.wake(&self.out) {
            self.changed.get_or_insert(now);
        }
        if self.changed.is_some_and(|c| c + PAUSE <= now) {
            self.changed = None;
            self.version += 1;
            self.say();
        }
    }
}

/// Be a provider until the input ends. `name` is that of the file that describes the widgets, without `.toml`.
pub fn run(io: Io, name: &str, provider: impl Provider) -> i32 {
    let (tell, heard) = mpsc::channel();
    let input = io.input;
    std::thread::spawn(move || {
        crate::input::read_from(input, |commands| drop(tell.send(commands)));
    });
    let out = SharedOut::new(io.output);
    // If someone chooses another language, `byo-widgets` asks again.
    crate::formats::observe(&out);
    let mut running = Running::new(out, name, provider);
    loop {
        let now = Instant::now();
        let next = running.next().unwrap_or(now + Duration::from_secs(3600));
        match heard.recv_timeout(next.saturating_duration_since(now)) {
            Ok(commands) => running.commands(commands),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return 0,
        }
        running.wake(Instant::now());
    }
}

/// A picture in base64, at most `size` pixels at its longer side
pub fn decode(data: &str, size: u32) -> Option<crate::icons::Picture> {
    use base64::Engine;
    let data = base64::engine::general_purpose::STANDARD.decode(data.trim());
    let data = data.ok()?;
    // Drawings go another way, as they could have files of this computer in them.
    let is_drawing = data.starts_with(&[0x1f, 0x8b]) || data.windows(4).any(|w| w == b"<svg");
    match is_drawing {
        true => None,
        false => crate::icons::decode(&data, size),
    }
}

/// An object that others have, as it is without one for each prop
pub fn prop<'a>(object: &'a crate::objects::Object, name: &str) -> Option<&'a str> {
    match object.props.get(name) {
        Some(PropValue::Str(value)) => Some(value),
        _ => None,
    }
}

/// An app that runs says that a widget of its would look different now. `kind` has the name of the file as well, as in `notes.recent`. `version` is anything that is another one then.
pub fn changed(page: &mut Page, kind: &str, version: &str) {
    let props = [val("kind", kind), val("version", version)];
    page.put(
        "widget-content",
        &format!("widget-{}", kind.replace('.', "-")),
        &props,
    );
}

/// Drawings that many widgets have
pub mod drawings {
    use std::fmt::Write;

    /// What isn't there yet, on backgrounds of any color
    pub const TRACK: &str = "#8a8f9c";

    fn svg(width: f64, height: f64, inside: &str) -> String {
        format!(
            "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 {width} {height}' width='{width}' height='{height}'>{inside}</svg>"
        )
    }

    /// Text in a drawing, such as a color, can't be anything else.
    fn safe(text: &str) -> String {
        let is_safe = |c: &char| c.is_ascii_alphanumeric() || "#.,()% -".contains(*c);
        text.chars().filter(is_safe).collect()
    }

    /// Rings in each other, from the outside in, each with how much of it is full and its two colors
    pub fn rings(all: &[(f64, &str, &str)], size: f64, width: f64) -> String {
        let mut inside = String::new();
        for (i, (share, from, to)) in all.iter().enumerate() {
            let (from, to) = (safe(from), safe(to));
            let radius = size / 2.0 - width / 2.0 - i as f64 * (width + 2.0);
            if radius <= 0.0 {
                break;
            }
            let around = radius * std::f64::consts::TAU;
            let full = share.clamp(0.0, 1.0) * around;
            let middle = size / 2.0;
            let _ = write!(
                inside,
                "<defs><linearGradient id='g{i}' x1='0' y1='0' x2='1' y2='1'><stop offset='0' stop-color='{from}'/>\
                 <stop offset='1' stop-color='{to}'/></linearGradient></defs>\
                 <circle cx='{middle}' cy='{middle}' r='{radius}' fill='none' stroke='{TRACK}' stroke-opacity='.22' stroke-width='{width}'/>"
            );
            if full > 0.5 {
                let _ = write!(
                    inside,
                    "<circle cx='{middle}' cy='{middle}' r='{radius}' fill='none' stroke='url(#g{i})' stroke-width='{width}' \
                     stroke-linecap='round' stroke-dasharray='{full:.2} {around:.2}' transform='rotate(-90 {middle} {middle})'/>"
                );
            }
        }
        svg(size, size, &inside)
    }

    /// A line through all values, which are from 0 to 1, with what is below it filled. `color` is that of the line.
    pub fn line(values: &[f64], color: &str, (width, height): (f64, f64)) -> String {
        let color = safe(color);
        let step = width / (values.len().max(2) - 1) as f64;
        let y = |v: f64| height - 1.5 - v.clamp(0.0, 1.0) * (height - 3.0);
        let points: Vec<(f64, f64)> = values
            .iter()
            .enumerate()
            .map(|(i, v)| (i as f64 * step, y(*v)))
            .collect();
        let Some(first) = points.first() else {
            return svg(width, height, "");
        };
        // Round, without going higher or lower than the values are
        let mut path = format!("M{:.1} {:.1}", first.0, first.1);
        for two in points.windows(2) {
            let middle = (two[0].0 + two[1].0) / 2.0;
            let _ = write!(
                path,
                "C{middle:.1} {:.1} {middle:.1} {:.1} {:.1} {:.1}",
                two[0].1, two[1].1, two[1].0, two[1].1
            );
        }
        let last = points.last().map_or(0.0, |p| p.0);
        svg(
            width,
            height,
            &format!(
                "<defs><linearGradient id='f' x1='0' y1='0' x2='0' y2='1'><stop offset='0' stop-color='{color}' stop-opacity='.45'/>\
                 <stop offset='1' stop-color='{color}' stop-opacity='0'/></linearGradient></defs>\
                 <path d='{path}L{last:.1} {height}L0 {height}Z' fill='url(#f)'/>\
                 <path d='{path}' fill='none' stroke='{color}' stroke-width='2' stroke-linecap='round' stroke-linejoin='round'/>"
            ),
        )
    }

    /// A bar for each value from 0 to 1, with one color for it
    pub fn bars(values: &[(f64, &str)], (width, height): (f64, f64)) -> String {
        let step = width / values.len().max(1) as f64;
        let thick = (step * 0.62).clamp(1.0, 9.0);
        let mut inside = String::new();
        for (i, (value, color)) in values.iter().enumerate() {
            let tall = (value.clamp(0.0, 1.0) * height).max(thick.min(height * 0.06));
            let _ = write!(
                inside,
                "<rect x='{:.1}' y='0' width='{thick:.1}' height='{height:.1}' rx='{:.1}' fill='{}' fill-opacity='0.18'/>",
                i as f64 * step + (step - thick) / 2.0,
                thick / 2.0,
                safe(color)
            );
            let _ = write!(
                inside,
                "<rect x='{:.1}' y='{:.1}' width='{thick:.1}' height='{tall:.1}' rx='{:.1}' fill='{}'/>",
                i as f64 * step + (step - thick) / 2.0,
                height - tall,
                (thick / 2.0).min(tall / 2.0),
                safe(color)
            );
        }
        svg(width, height, &inside)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::out::test_out;
    use byo::parser::parse;

    struct Lamp {
        is_on: bool,
    }

    impl Provider for Lamp {
        fn start(&mut self, out: &SharedOut) {
            out.batch(|em| em.observe_many(&["battery"]));
        }

        fn questions(&mut self, ask: &Ask, _: &ObjectTree) -> Vec<Question> {
            match &*ask.kind {
                "asks" => vec![Question::new("events", "calendar:all", vec![])],
                _ => vec![],
            }
        }

        fn draw(&mut self, ask: &Ask, tree: &ObjectTree, answers: &Answers) -> Timeline {
            let count = answers.first().and_then(|a| get(a, "count")).unwrap_or("-");
            let text = format!(
                "{} {} {} {count}",
                self.is_on,
                ask.config.or("color", "red"),
                tree.objects_of_type("battery").len()
            );
            let now = Timeline::new().at(ask.now, "bg-accent", |page| page.text("t", &text, ""));
            now.reload(ask.now + 60)
        }

        fn press(&mut self, _: &Ask, press: &Press, _: &ObjectTree, _: &SharedOut) {
            self.is_on = press.value == "on";
        }

        fn settings(&mut self, ask: &Ask, _: &ObjectTree, page: &mut Page) {
            page.text("color-now", ask.config.or("color", "red"), "");
        }
    }

    fn lamp() -> (Running<Lamp>, impl Fn(&mut Running<Lamp>, &str) -> String) {
        let (out, take) = test_out();
        let mut lamp = Running::new(out, "lamp", Lamp { is_on: false });
        lamp.now = || 1000;
        let begin = take();
        let observe = begin.find("#observe battery").unwrap();
        assert!(
            begin
                .find("+widget-provider provider name=lamp version=0")
                .unwrap()
                > observe
        );
        (lamp, move |lamp, commands| {
            lamp.commands(parse(commands).unwrap());
            take()
        })
    }

    #[test]
    fn it_draws_what_is_asked() {
        let (mut lamp, send) = lamp();
        send(&mut lamp, "+battery h:b level=10");
        let out = send(
            &mut lamp,
            "?timeline 3 provider kind=a id=w1 size=small config='color=blue'",
        );
        assert!(out.contains(".timeline 3 entries="), "{out}");
        assert!(out.contains("false blue 1 -"), "{out}");
        assert!(out.contains("reload=1060"), "{out}");
        let out = send(&mut lamp, "!press 0 provider kind=a action=turn value=on");
        assert!(out.contains("!ack press 0 handled=true"), "{out}");
        assert!(send(&mut lamp, "?timeline 4 provider kind=a").contains("true red"));
    }

    #[test]
    fn it_waits_for_answers() {
        let (mut lamp, send) = lamp();
        let out = send(&mut lamp, "?timeline 3 provider kind=asks");
        assert!(out.contains("?events 1 calendar:all") && !out.contains(".timeline"));
        assert!(send(&mut lamp, ".events 1 count=7").contains("red 0 7"));
        // Nobody answers this one.
        let out = send(&mut lamp, "?timeline 4 provider kind=asks");
        assert!(!out.contains(".timeline"));
        lamp.wake(Instant::now() + PATIENCE);
        assert!(lamp.waiting.is_empty() && lamp.asked.is_empty());
        assert!(send(&mut lamp, ".events 2 count=7").contains(".timeline 4"));
    }

    #[test]
    fn what_changes_is_told_once() {
        let (mut lamp, send) = lamp();
        send(&mut lamp, "+battery h:b level=10");
        send(&mut lamp, "@battery h:b level=11");
        assert!(lamp.next().is_some());
        lamp.wake(Instant::now() + PAUSE);
        let out = send(&mut lamp, "");
        assert_eq!(out.matches("+widget-provider").count(), 1);
        assert!(out.contains("version=1"), "{out}");
        assert!(lamp.next().is_none());
    }

    #[test]
    fn settings_are_a_dialog() {
        let (mut lamp, send) = lamp();
        let out = send(
            &mut lamp,
            "!settings 0 provider id=w1 kind=a title=Lamp config='color=blue'",
        );
        assert!(out.contains("+app-window settings-w1 title=Lamp"), "{out}");
        assert!(out.contains("content=blue"), "{out}");
        let out = send(&mut lamp, "!change 0 color value=green");
        assert!(out.contains("+widget-settings settings widget=w1 config=\"color=green\""));
        let out = send(&mut lamp, "!press 1 settings-done");
        assert!(
            out.contains("-app-window settings-w1") && out.contains("-widget-settings settings")
        );
        // Nothing is open any more.
        assert!(send(&mut lamp, "!change 1 color value=red").contains("handled=false"));
    }

    #[test]
    fn what_was_chosen() {
        let mut config = Config::read("a=1\nb=x=y\nnothing");
        assert_eq!((config.or("a", "2"), config.or("c", "2")), ("1", "2"));
        assert_eq!(config.get("b"), Some("x=y"));
        config.set("c", "two\nlines");
        assert_eq!(config.text(), "a=1\nb=x=y\nc=two lines");
        assert!(config.is("d", true) && !config.is("a", true));
    }

    #[test]
    fn drawings_can_be_drawn() {
        let all = [
            drawings::rings(
                &[(0.4, "#f00", "#00f"), (2.0, "red' x='", "#00f")],
                50.0,
                6.0,
            ),
            drawings::line(&[0.0, 0.5, 1.0], "#f00", (80.0, 30.0)),
            drawings::bars(&[(0.0, "#f00"), (1.0, "#0f0")], (80.0, 30.0)),
        ];
        for svg in &all {
            let picture = crate::icons::drawing(svg, 64).unwrap();
            assert!(picture.rgba.iter().any(|c| *c != 0), "{svg}");
        }
        drawings::line(&[], "#f00", (80.0, 30.0));
    }
}

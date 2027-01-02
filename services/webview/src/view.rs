//! One `web-view`: what its app wants, and what is known about its page.

use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::time::Instant;

use byo::Prop;
use byo_kit::component;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts};
use byo_kit::props::{get, has, number};
use byo_kit::tr;

use crate::asks::Ask;
use crate::cards;
use crate::extension::Role;
use crate::fingers::Fingers;
use crate::frames::Frames;
use crate::html;
use crate::launch::Launch;
use crate::over::{Over, Picture};
use crate::place::Place;
use crate::platform::Pixels;
use crate::url::Url;
use crate::wire::Value;

/// What the standard Edit menu can do with a page. The engine doesn't say what makes sense now.
const EDITS: [&str; 7] = [
    "undo",
    "redo",
    "cut",
    "copy",
    "paste",
    "paste-plain",
    "select-all",
];

/// The same for a document of someone else, where nothing can be typed
const READS: [&str; 2] = ["copy", "select-all"];

/// What the buttons of the window cover at the top, all in our pixels
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TitleBar {
    pub height: f64,
    /// How wide the corners with buttons are
    pub left: f64,
    pub right: f64,
}

impl TitleBar {
    /// The highest one that makes sense. What is below it is always for the page.
    const HIGHEST: f64 = 64.0;

    /// `height left right`
    fn parse(text: &str) -> Option<Self> {
        let sides = text.split_whitespace().map(|s| s.parse::<f64>().ok());
        let sides: Vec<f64> = sides.collect::<Option<_>>()?;
        let [height, left, right] = sides[..] else {
            return None;
        };
        let is_fine = |side: f64| (0.0..=1000.0).contains(&side);
        let is_bar = height > 0.0 && height <= Self::HIGHEST && is_fine(left) && is_fine(right);
        is_bar.then_some(Self {
            height,
            left,
            right,
        })
    }
}

/// If the page has nothing to drag its window by, or hasn't said so, this much of the upper edge is for that.
const THIN: f64 = 8.0;

/// It has to be at least that wide, or it doesn't count.
const WIDE: u32 = 40;

/// What the app says
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Settings {
    pub url: String,
    /// A page that the app has made itself
    pub html: Option<String>,
    /// That it has from someone else, who may want something bad
    pub is_untrusted: bool,
    pub has_remote: bool,
    pub is_private: bool,
    /// Other pages aren't opened here
    pub scope: Option<Url>,
    /// It is an installed app, and these pages belong to it.
    pub app_scope: Option<Url>,
    /// What such an app looks like, such as `standalone`
    pub display: String,
    /// One that another view has opened
    pub page: Option<u64>,
    pub is_full: bool,
    pub is_hidden: bool,
    /// The window that dialogs belong to
    pub window: Option<String>,
    /// What notifications and so on say whose they are
    pub app: String,
    pub app_id: String,
    /// Keys that the page doesn't get
    pub keys: Vec<String>,
    /// The page of an installed app is below the buttons of its window.
    pub title_bar: Option<TitleBar>,
    class: String,
    layout: Vec<Prop>,
    events: Vec<String>,
}

impl Settings {
    /// `client` is whose it is.
    pub fn parse(client: &str, props: &[Prop]) -> Self {
        let text = |name| get(props, name).unwrap_or_default().to_owned();
        let is_on = |name| has(props, name) && get(props, name) != Some("false");
        let words = |name| -> Vec<String> {
            let all = get(props, name).unwrap_or_default().split([',', ' ']);
            all.filter(|w| !w.is_empty()).map(str::to_owned).collect()
        };
        let layout = ["width", "height", "order"].into_iter();
        let layout = layout.filter_map(|name| Some(val(name, get(props, name)?)));
        let window = get(props, "window").map(|w| match w.contains(':') {
            true => w.to_owned(),
            false => format!("{client}:{w}"),
        });
        Self {
            url: text("url"),
            html: get(props, "html").map(str::to_owned),
            is_untrusted: is_on("untrusted"),
            has_remote: is_on("remote-content"),
            is_private: is_on("private"),
            scope: get(props, "scope").and_then(Url::parse),
            app_scope: get(props, "app-scope")
                .and_then(Url::parse)
                .filter(Url::is_safe),
            display: text("display"),
            page: get(props, "page").and_then(|p| p.parse().ok()),
            is_full: is_on("fullscreen"),
            is_hidden: is_on("hidden"),
            window,
            app: text("app-name"),
            app_id: text("app-id"),
            keys: words("own-keys"),
            title_bar: get(props, "title-bar").and_then(TitleBar::parse),
            class: text("class"),
            layout: layout.collect(),
            events: words("events"),
        }
    }

    pub fn wants(&self, event: &str) -> bool {
        self.events.iter().any(|e| e == event)
    }

    pub fn place(&self, client: &str) -> Place {
        let client = client.to_owned();
        // Those that attach themselves are called something else each time.
        let is_known = !client.starts_with("attached-");
        match self.is_untrusted {
            true => Place::Document {
                client,
                has_remote: self.has_remote,
            },
            false if self.is_private || !is_known => Place::Private(client),
            false => Place::Own(client),
        }
    }

    /// What its pages can do
    pub fn role(&self) -> Role {
        match &self.app_scope {
            Some(scope) if self.html.is_none() => Role::App {
                scope: scope.clone(),
                display: self.display.clone(),
            },
            _ => Role::Plain,
        }
    }
}

/// Why there is no page to see
#[derive(Debug, Clone, PartialEq)]
pub enum Trouble {
    /// The engine isn't there, or on its way.
    Missing(component::Shown),
    Failed(String),
}

pub struct View {
    pub n: u64,
    pub id: String,
    pub client: String,
    pub settings: Settings,
    pub place: Place,
    /// What the engine calls it, once there is one
    pub view: Option<u64>,
    pub url: String,
    pub title: String,
    pub is_loading: bool,
    pub can_back: bool,
    pub can_forward: bool,
    pub zoom: f64,
    pub is_muted: bool,
    pub is_audible: bool,
    /// Where text would go: `InputMethodState`
    pub ime: Value,
    pub frames: Frames,
    /// Which `buffer` it is, as there is a new one for another engine
    pub generation: u32,
    pub has_picture: bool,
    pub asks: VecDeque<Ask>,
    /// What was typed into the fields of the first one
    pub typed: HashMap<usize, String>,
    /// What the context menu is about
    pub about: Option<Value>,
    /// The menu of a `select` that is open, by the number of the request
    pub picking: Option<u64>,
    /// One that the page has drawn, which has to stay
    pub drawn_cursor: Option<Rc<Pixels>>,
    pub cursor: String,
    pub background: Option<u32>,
    /// How large it is, and how many pixels of the screen are one of ours
    pub space: (f64, f64),
    pub ratio: f64,
    /// Who wants to know what is on the page, and where one thing in it is
    pub readers: Vec<(u64, Option<i64>)>,
    /// A place in the page for something that has to be next to it
    pub spot: Option<[f64; 4]>,
    pub is_awake: bool,
    /// Someone is asked for files.
    pub has_dialog: bool,
    /// Who has the focus here
    pub seat: Option<String>,
    /// That seat only has it for something that is on top of others.
    pub is_over: bool,
    /// The last `app-actions` for it
    pub said_actions: Vec<Prop>,
    /// Where someone last pressed, or let go
    pub pointer: Option<(f64, f64)>,
    /// The last page that wasn't opened, as it isn't in the scope
    pub refused: String,
    pub trouble: Option<Trouble>,
    /// The page of an installed app that is there, for [`bridge`](crate::bridge)
    pub port: Option<u64>,
    /// Where that page has nothing that takes clicks at the height of the title bar, in its own pixels
    pub places: Option<Vec<(u32, u32)>>,
    /// What it was told about the title bar, and by which port
    pub told_bar: Option<(u64, serde_json::Value)>,
    /// What was pressed is for the window, so the page doesn't hear about the rest of it.
    pub is_for_window: bool,
    pub fingers: Fingers,
    /// What is drawn on top of the page
    pub over: Over,
    /// What the next page of it gets
    pub launch: Option<Launch>,
    press: Option<(Instant, (f64, f64), i32)>,
    parts: Parts,
    /// What the app knows
    said: Vec<Prop>,
}

impl View {
    fn edits(&self) -> &'static [&'static str] {
        match self.settings.is_untrusted {
            true => &READS,
            false => &EDITS,
        }
    }

    pub fn can_do(&self, name: &str) -> bool {
        self.edits().contains(&name)
    }

    /// The props of the `app-actions` while a seat has the focus here, see `DESKTOP.md`. `more` and `off` are about
    /// speech: what is possible now, and what isn't.
    pub fn actions(&self, seat: &str, [more, off]: [Vec<&str>; 2]) -> Vec<Prop> {
        let names = [self.edits(), more.as_slice()].concat();
        let mut props = vec![val("for", &*self.id), val("names", names.join(" "))];
        props.extend((!off.is_empty()).then(|| val("disabled", off.join(" "))));
        props.push(val("seat", seat));
        props.extend(self.is_over.then(|| flag("over")));
        props
    }

    pub fn new(n: u64, id: String, settings: Settings) -> Self {
        let client = id.split(':').next().unwrap_or_default().to_owned();
        Self {
            n,
            place: settings.place(&client),
            client,
            id,
            url: settings.url.clone(),
            settings,
            view: None,
            title: String::new(),
            is_loading: false,
            can_back: false,
            can_forward: false,
            zoom: 1.0,
            is_muted: false,
            is_audible: false,
            ime: Value::Empty,
            frames: Frames::default(),
            generation: 0,
            has_picture: false,
            asks: VecDeque::new(),
            typed: HashMap::new(),
            about: None,
            picking: None,
            drawn_cursor: None,
            cursor: "default".into(),
            background: None,
            space: (0.0, 0.0),
            ratio: 1.0,
            readers: Vec::new(),
            spot: None,
            is_awake: false,
            has_dialog: false,
            seat: None,
            is_over: false,
            said_actions: Vec::new(),
            pointer: None,
            refused: String::new(),
            trouble: None,
            port: None,
            places: None,
            told_bar: None,
            is_for_window: false,
            fingers: Fingers::default(),
            over: Over::default(),
            launch: None,
            press: None,
            parts: Parts::default(),
            said: Vec::new(),
        }
    }

    /// Whether what is at an address belongs to the installed app that is shown here
    pub fn is_of_app(&self, url: &str) -> bool {
        let is_app = self.place.keeps() && self.settings.role() != Role::Plain;
        let scope = self.settings.app_scope.as_ref().filter(|_| is_app);
        scope.is_some_and(|scope| Url::parse(url).is_some_and(|url| url.is_within(scope)))
    }

    /// The title bar that the page is below, if it is one of an installed app
    fn title_bar(&self) -> Option<TitleBar> {
        let is_bare = self.settings.app_scope.is_some() && !self.settings.is_full;
        self.settings.title_bar.filter(|_| is_bare)
    }

    /// Where a link of a document goes, as the app means it
    pub fn link_of(&self, url: &str) -> Option<String> {
        match self.settings.html.is_some() && !self.settings.is_untrusted {
            true => html::own_link_of(url),
            false => html::link_of(url),
        }
    }

    /// How much larger the page is than usual
    pub fn times(&self) -> f64 {
        if self.zoom > 0.1 { self.zoom } else { 1.0 }
    }

    /// Whether what someone does there is for the window. That is only so next to its buttons, and at their height, so
    /// a page can't get more of it, nor keep all of it to itself.
    pub fn is_for_window_at(&self, props: &[Prop]) -> bool {
        let side = |name| number(props, name).unwrap_or(-1.0);
        let (x, y) = (side("x"), side("y"));
        let Some(bar) = self.title_bar().filter(|b| (0.0..b.height).contains(&y)) else {
            return false;
        };
        if x < bar.left || x >= self.space.0 - bar.right {
            return true;
        }
        let places = self.places.iter().flatten();
        let is_wide = places.clone().map(|(_, width)| width).sum::<u32>() >= WIDE;
        let x = x / self.times();
        let mut places = places.map(|(at, width)| (f64::from(*at), f64::from(*at + *width)));
        match is_wide {
            true => places.any(|(from, to)| x >= from && x < to),
            false => y < THIN,
        }
    }

    /// What the page has to hear about the title bar, if that is something new
    pub fn bar_news(&mut self) -> Option<(u64, serde_json::Value)> {
        let (port, bar) = (self.port?, self.title_bar());
        if bar.is_none() && self.told_bar.is_none() {
            // It never had any.
            return None;
        }
        let times = self.times();
        let side = |side: f64| (side / times * 100.0).round() / 100.0;
        let message = match bar {
            Some(bar) => serde_json::json!({
                "kind": "title-bar",
                "height": side(bar.height),
                "left": side(bar.left),
                "right": side(bar.right),
            }),
            None => serde_json::json!({ "kind": "title-bar" }),
        };
        let news = Some((port, message)).filter(|news| self.told_bar.as_ref() != Some(news))?;
        self.told_bar = Some(news.clone());
        Some(news)
    }

    pub fn pixels(&self) -> String {
        format!("pixels{}-{}", self.generation, self.n)
    }

    /// What `Hub::ViewState` says
    pub fn learn(&mut self, state: &Value) {
        self.url = state.get("displayed_url").text();
        self.title = state.get("title").text();
        self.is_loading = state.get("is_loading").flag();
        self.can_back = state.get("can_navigate_back").flag();
        self.can_forward = state.get("can_navigate_forward").flag();
        self.zoom = state.get("zoom_level").number();
        self.is_muted = state.get("page_mute_state").is("Muted");
        self.is_audible = state.get("plays_audio_indicator_visible").flag();
        self.ime = state.get("input_method_state").clone();
    }

    pub fn takes_text(&self) -> bool {
        self.ime.get("is_enabled").flag()
    }

    /// How many presses there were in the same place
    pub fn count(&mut self, props: &[Prop], now: Instant) -> i32 {
        let side = |name| number(props, name).unwrap_or(0.0);
        let at = (side("x"), side("y"));
        let is_again = |(then, old, _): &(Instant, (f64, f64), i32)| {
            now.duration_since(*then).as_millis() < 400
                && (old.0 - at.0).abs() < 5.0
                && (old.1 - at.1).abs() < 5.0
        };
        let count = self
            .press
            .filter(is_again)
            .map_or(1, |(.., count)| count + 1);
        self.press = Some((now, at, count));
        count
    }

    pub fn last_count(&self) -> i32 {
        self.press.map_or(1, |(.., count)| count)
    }

    /// `rect` is in pixels of the screen.
    pub fn set_spot(&mut self, rect: &Value) {
        let side = |name| rect.get(name).number() / self.ratio;
        self.spot = Some(["x", "y", "width", "height"].map(side));
    }

    // What it looks like

    fn root(&self) -> Vec<Prop> {
        let class = match self.settings.is_hidden {
            true => "hidden".to_owned(),
            false => format!("relative overflow-clip {}", self.settings.class),
        };
        let mut props = vec![val("class", class), val("events", "resize")];
        props.extend_from_slice(&self.settings.layout);
        props
    }

    /// How round the view is, for what fills it
    fn corners(&self) -> String {
        let classes = self.settings.class.split_whitespace();
        let round = classes.filter(|c| c.starts_with("rounded"));
        round.collect::<Vec<_>>().join(" ")
    }

    /// `more` is what else is in it.
    fn page(&self, more: impl FnOnce(&mut Page)) -> Part {
        Part::new("view", format!("page-{}", self.n), |id, page| {
            let class = format!("absolute inset-0 overflow-clip {}", self.corners());
            let mut props = vec![
                val("class", class),
                flag("focusable"),
                // `?page-contents` says what is on it.
                flag("page-contents"),
                val("cursor", &*self.cursor),
            ];
            let mut input = cards::input(self.takes_text(), cards::purpose(&self.ime));
            if self.title_bar().is_some() {
                // The window would take these for its own at this height.
                let events = get(&input, "events").unwrap_or_default();
                let events = val("events", format!("{events},click,dblclick"));
                input.retain(|p| p.key() != "events");
                input.push(events);
            }
            props.extend(
                input
                    .into_iter()
                    .filter(|p| !matches!(p, Prop::Remove { .. })),
            );
            props.extend(self.is_awake.then(|| flag("keep-awake")));
            // Until something was drawn, it is what the app has put in.
            let color = self.background.filter(|_| self.has_picture);
            props.extend(color.map(|c| val("background-color", format!("#{:06x}", c & 0xff_ffff))));
            page.put_with("view", id, &props, |page| {
                if self.has_picture {
                    self.picture(page);
                }
                if let Some([x, y, width, height]) = self.spot {
                    let props = [
                        val("class", "absolute pointer-events-none"),
                        val("left", format!("{x:.1}")),
                        val("top", format!("{y:.1}")),
                        val("width", format!("{:.1}", width.max(1.0))),
                        val("height", format!("{:.1}", height.max(1.0))),
                    ];
                    page.put("view", &format!("spot-{}", self.n), &props);
                }
                more(page);
            });
        })
    }

    fn picture(&self, page: &mut Page) {
        let (size, ratio) = (self.frames.size, self.frames.ratio);
        let class = format!(
            "absolute left-0 top-0 pointer-events-none {}",
            self.corners()
        );
        let props = [
            val("class", class),
            val("width", format!("{:.2}", f64::from(size.0) / ratio)),
            val("height", format!("{:.2}", f64::from(size.1) / ratio)),
            val("background-image", format!("$buf({})", self.pixels())),
            val(
                "background-image-source",
                format!("0 0 {} {}", size.0, size.1),
            ),
        ];
        page.put("view", &format!("picture-{}", self.n), &props);
    }

    /// What the app has put in, until there is something of the page
    fn still(&self) -> Part {
        Part::new("view", format!("still-{}", self.n), |id, page| {
            let class = "absolute inset-0 flex items-center justify-center pointer-events-none";
            page.view(id, class, |page| page.slot("_", |_| ()));
        })
    }

    fn note(&self, trouble: &Trouble) -> Part {
        const PLACE: &str =
            "absolute inset-0 flex-col items-center justify-center gap-3 p-6 bg-surface";
        let n = self.n;
        let error = match trouble {
            Trouble::Missing(shown) => {
                return Part::new("view", format!("trouble-{n}"), |id, page| {
                    page.view(id, PLACE, |page| shown.draw(&format!("-{n}"), page));
                });
            }
            Trouble::Failed(error) => error,
        };
        Part::new("view", format!("trouble-{n}"), |id, page| {
            page.view(id, PLACE, |page| {
                let class = "text-base font-semibold text-fg text-center";
                page.text(
                    &format!("trouble-title-{n}"),
                    tr!("This page can’t be displayed"),
                    class,
                );
                let class = "text-sm text-fg-muted text-center max-w-md";
                page.text(&format!("trouble-text-{n}"), error, class);
                let props = [val("label", tr!("Try Again"))];
                page.put("button", &format!("do-again-{n}"), &props);
            });
        })
    }

    fn parts_now(&self) -> Vec<Part> {
        if let Some(trouble) = &self.trouble {
            return vec![self.note(trouble)];
        }
        let mut parts = vec![self.page(|_| ())];
        if !self.has_picture {
            parts.push(self.still());
        }
        if let Some(ask) = self.asks.front() {
            let n = self.n;
            parts.push(Part::new("view", format!("veil-{n}"), |id, page| {
                let class = "absolute inset-0 flex-col items-center bg-black/25 p-4 pt-10";
                let props = [val("class", class), val("events", "pointerdown")];
                page.put_with("view", id, &props, |page| {
                    cards::card("", n, &self.url, ask, page);
                });
            }));
        }
        parts
    }

    /// All of it, for the answer to `?expand`
    pub fn expand(&mut self, page: &mut Page) {
        let (root, mut parts) = (format!("root-{}", self.n), self.parts_now());
        // They are in there now, so only what changes later has to be sent.
        self.parts.clear();
        self.parts.update(&root, parts.clone(), &mut Page::new(()));
        if self.trouble.is_none() {
            let mut over = std::mem::take(&mut self.over);
            parts[0] = self.page(|page| over.make(self.n, page));
            self.over = over;
        }
        page.put_with("view", &root, &self.root(), |page| {
            parts.into_iter().for_each(|part| part.draw(page));
        });
    }

    /// What is different
    pub fn update(&mut self, page: &mut Page) {
        let parts = self.parts_now();
        self.parts.update(&format!("root-{}", self.n), parts, page);
        self.update_over(page);
    }

    /// The same, if only what is on top of the page can be different
    pub fn update_over(&mut self, page: &mut Page) {
        if self.trouble.is_some() {
            return self.over.remove(page);
        }
        let picture = self.has_picture.then(|| Picture {
            image: format!("$buf({})", self.pixels()),
            size: self.frames.size,
            ratio: self.frames.ratio,
        });
        self.over.draw(self.n, picture.as_ref(), page);
    }

    /// What the app gets to know as `!state`, if it is new
    pub fn news(&mut self) -> Option<Vec<Prop>> {
        let mut props = vec![
            val("url", &*self.url),
            val("title", &*self.title),
            val("zoom", format!("{:.2}", self.zoom)),
        ];
        let error = match &self.trouble {
            Some(Trouble::Missing(_)) => Some("no-engine"),
            Some(Trouble::Failed(_)) => Some("failed"),
            None if matches!(self.asks.front(), Some(Ask::Crashed)) => Some("crashed"),
            None => None,
        };
        props.extend(error.map(|e| val("error", e)));
        let flags = [
            ("loading", self.is_loading),
            ("back", self.can_back),
            ("forward", self.can_forward),
            ("muted", self.is_muted),
            ("audible", self.is_audible),
        ];
        props.extend(
            flags
                .iter()
                .filter(|(_, is)| *is)
                .map(|(name, _)| flag(name)),
        );
        if !self.settings.wants("state") || self.said == props {
            return None;
        }
        self.said.clone_from(&props);
        Some(props)
    }
}

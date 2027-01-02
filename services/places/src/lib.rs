//! Maps in the windows of apps, with what they put on them, and the panel with which people choose a place. See `PLACES.md`.

mod asking;
mod choice;
mod chooser;
mod colors;
mod maps;
mod marks;
mod pickers;
mod saved;
#[cfg(test)]
mod tests;
mod view;

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::pipes::Io;
use byo::protocol::RequestKind;
use byo::{Command, Prop};
use byo_kit::objects::local;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::panels::Windows;
use byo_kit::props::{self, get, has, number};
use byo_map::cache;
use byo_map::consent::{ASK, Consent};
use byo_map::geo::Place;
use byo_map::gpu::Devices;
use byo_map::ids::Ids;
use byo_map::loader::{Loader, News};
use byo_map::locate::{self, Found};
use byo_map::map::{Change, Map, Requests};
use byo_map::painters::{self, Painted, Painters};
use byo_map::search::{self, Question};
use byo_map::skyline::{self, Skyline};
use byo_map::sources::{DOMAIN, SETTINGS, Sources};
use byo_map::stage::{self, Renderer, Stage};
use colors::Palette;
use maps::move_marks;
use marks::{Kind, Mark};
use pickers::{Object, Panel};
use saved::Saved;
use view::{Common, View};

/// Whose panel it looks like to others
const APP: &str = "org.byo.Maps";

const PICKERS: [&str; 2] = ["location-well", "location-dialog"];
const CLAIMED: [&str; 7] = [
    "map-view",
    "map-pin",
    "map-line",
    "map-area",
    "map-item",
    "location-well",
    "location-dialog",
];
const HANDLED: [&str; 5] = [
    "map-view?show-place",
    "map-view?fit",
    "map-view?focus",
    "location-well?focus",
    "location-well?open",
];

/// The rest of the settings of Maps that count here, next to where the map is from
const ALSO: [(&str, &str); 3] = [
    ("search-allowed", ASK),
    ("wheel", "move"),
    ("units", "metric"),
];

/// Only there to know how large the screen is
const SCREEN: &str = "places-screen";
/// If the settings don't say anything for this long, nobody does.
const PATIENCE: Duration = Duration::from_secs(2);

enum Input {
    Commands(Vec<Command>),
    /// From the threads of the map with this number
    News(u64, News),
    Painted(u64, Painted),
    Skyline(u64, io::Result<skyline::Picture>),
    Stage(u64, stage::News),
    Answer(search::Answer),
    Located(Result<Found, String>),
    End,
}

/// What someone wants to know from a server. It waits until they have agreed that it is sent.
#[derive(Debug, Clone, PartialEq)]
enum Wish {
    Search(String),
    /// What is at a place
    Address(Place),
}

/// A map in a window
struct Shown {
    /// Its parts are called `m`, this, a dash and a name.
    number: u64,
    view: View,
    /// Its threads are there. They come with the first picture, as many maps are never seen.
    has_begun: bool,
    /// Its views were sent.
    is_there: bool,
    drag: Option<Drag>,
}

/// A pin that someone moves
struct Drag {
    mark: String,
    /// Where it was, and how far from its tip it was taken
    from: Option<Place>,
    by: (f64, f64),
    start: (f64, f64),
    has_moved: bool,
}

/// What makes the threads that work for a map, whose number they are told
trait Workers {
    fn loader(&self, number: u64) -> Loader;
    fn painters(&self, number: u64) -> Painters;
    fn begin(&self, number: u64, map: &mut Map);
    fn locate(&self);
}

struct Threads {
    sender: Sender<Input>,
    loader: Loader,
    painters: Painters,
    devices: Devices,
}

fn ids(number: u64) -> Ids {
    Ids::new(format!("m{number}-"))
}

impl Workers for Threads {
    fn loader(&self, number: u64) -> Loader {
        let tell = self.sender.clone();
        self.loader
            .another(move |news| drop(tell.send(Input::News(number, news))))
    }

    fn painters(&self, number: u64) -> Painters {
        let tell = self.sender.clone();
        self.painters
            .another(move |painted| drop(tell.send(Input::Painted(number, painted))))
    }

    fn begin(&self, number: u64, map: &mut Map) {
        let tell = self.sender.clone();
        map.skyline = Skyline::new(ids(number), move |picture| {
            drop(tell.send(Input::Skyline(number, picture)));
        });
        let renderer = std::env::var("BYO_MAPS_RENDERER").unwrap_or_default();
        let tell = self.sender.clone();
        map.use_stage(Stage::new(
            ids(number),
            Renderer::by_name(&renderer),
            &self.devices,
            move |news| drop(tell.send(Input::Stage(number, news))),
        ));
    }

    fn locate(&self) {
        let tell = self.sender.clone();
        std::thread::spawn(move || {
            let found = |found| {
                drop(tell.send(Input::Located(Ok(found))));
                false
            };
            if let Err(e) = locate::find(found) {
                drop(tell.send(Input::Located(Err(e))));
            }
        });
    }
}

struct Places {
    out: SharedOut,
    workers: Box<dyn Workers>,
    web: Sender<Question>,
    began: Instant,
    common: Common,
    sources: Sources,
    /// The settings that nothing was heard about yet. Before that, nobody is asked for anything.
    waits_for: Vec<&'static str>,
    /// The computer that may be asked for places
    allowed: String,
    appearance: Vec<Prop>,
    opener: Option<String>,
    language: String,

    /// By the ID of a `map-view`, or [`pickers::map_key`]
    maps: BTreeMap<String, Shown>,
    /// By their ID, or that of the map for the pin of a chooser
    marks: HashMap<String, Mark>,
    /// Which maps wait to know where the computer is, and whether that is chosen then
    locating: Vec<(String, bool)>,

    objects: HashMap<String, Object>,
    /// By the app that has it
    panels: HashMap<String, Panel>,
    windows: Windows,
    saved: Saved,
    screen: (f64, f64),
    /// The panels that wait to know where their window is
    measures: HashMap<u64, String>,

    /// What someone wants to know in the chooser with this number, if they haven't agreed yet
    wish: Option<(u64, Wish, Consent)>,
    /// The question is open.
    is_asking: bool,
    /// What was asked: the number of the question, that of the chooser, and what it is about
    asked: Option<(u64, u64, Wish)>,
    questions: u64,

    next: u64,
    requests: Requests,
    sequences: HashMap<&'static str, u64>,
}

impl Places {
    fn new(out: SharedOut, workers: Box<dyn Workers>, web: Sender<Question>, saved: Saved) -> Self {
        byo_kit::formats::observe(&out);
        out.batch(|em| {
            em.claim_many(&CLAIMED)?;
            em.handle_many(&HANDLED)?;
            em.observe_many(&["window-info", "theme", "appearance", "opener"])?;
            for (key, value) in SETTINGS.iter().chain(&ALSO) {
                let props = [
                    val("domain", DOMAIN),
                    val("key", *key),
                    val("default", *value),
                ];
                em.upsert("setting", &format!("opt-{key}"), &props)?;
            }
            Ok(())
        });
        let screen = [
            val("order", "-1000"),
            val(
                "class",
                "absolute left-0 top-0 w-full h-full pointer-events-none",
            ),
            val("events", "resize"),
        ];
        out.page(|page| page.put("view", SCREEN, &screen));
        let language = search::language();
        Self {
            out,
            workers,
            web,
            began: Instant::now(),
            common: Common {
                sources: None,
                languages: search::own_languages(&language),
                palette: Palette {
                    accent: [0, 0x7a, 0xff],
                    is_dark: true,
                },
                has_motion: true,
                wheel_zooms: false,
                is_imperial: false,
            },
            sources: Sources::default(),
            waits_for: SETTINGS.iter().chain(&ALSO).map(|(key, _)| *key).collect(),
            allowed: ASK.to_owned(),
            appearance: Vec::new(),
            opener: None,
            language,
            maps: BTreeMap::new(),
            marks: HashMap::new(),
            locating: Vec::new(),
            objects: HashMap::new(),
            panels: HashMap::new(),
            windows: Windows::default(),
            saved,
            screen: (1280.0, 800.0),
            measures: HashMap::new(),
            wish: None,
            is_asking: false,
            asked: None,
            questions: 0,
            next: 0,
            requests: Requests::default(),
            sequences: HashMap::new(),
        }
    }

    fn next_number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn emit(&mut self, kind: &'static str, object: &str, props: &[Prop]) {
        let next = self.sequences.entry(kind).or_default();
        let seq = *next;
        *next += 1;
        self.out.batch(|em| em.event(kind, seq, object, props));
    }

    /// Returns the number of it, which no other request has, also not one of a map.
    fn request(&self, kind: &str, target: &str, props: &[Prop]) -> u64 {
        let seq = self.requests.get() + 1;
        self.requests.set(seq);
        self.out.batch(|em| em.request(kind, seq, target, props));
        seq
    }

    fn map_by_number(&mut self, number: u64) -> Option<(String, &mut Shown)> {
        let found = self.maps.iter_mut().find(|(_, s)| s.number == number);
        found.map(|(key, shown)| (key.clone(), shown))
    }

    // -- what people do ---------------------------------------------------------------------------

    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> (bool, bool) {
        let id = local(id);
        if id == SCREEN {
            let side = |name| number(props, name).unwrap_or(0.0);
            if kind == "resize" {
                self.screen = (side("width"), side("height"));
            }
            return (false, false);
        }
        if let Some(key) = id.strip_prefix("opt-") {
            if kind == "change" {
                self.learn_setting(key, get(props, "value").unwrap_or_default());
            }
            return (true, false);
        }
        if self.consent_event(kind, id, props) {
            return (true, false);
        }
        let mut letters = id.chars();
        let what = letters.next();
        let Some((number, part)) = letters.as_str().split_once('-') else {
            return (false, false);
        };
        let Ok(number) = number.parse::<u64>() else {
            return (false, false);
        };
        match what {
            Some('m') => self.map_event(number, part, kind, props),
            Some('k') => (self.mark_event(number, kind, props), false),
            Some('l') => (self.picker_event(number, part, kind, props), false),
            _ => (false, false),
        }
    }

    // -- what programs say ------------------------------------------------------------------------

    fn expand(&mut self, seq: u64, object: &str, props: &[Prop]) {
        let kind = get(props, "kind").unwrap_or_default();
        if kind == "map-view" {
            self.expand_map(seq, object, props);
        } else if let Some(kind) = Kind::by_name(kind) {
            self.expand_mark(seq, object, kind, props);
        } else {
            self.expand_picker(seq, object, props);
        }
    }

    fn removed(&mut self, kind: &str, id: &str) {
        match kind {
            "window-info" => self.window_removed(id),
            "opener" => self.opener = None,
            "map-view" => self.drop_map(id),
            _ if PICKERS.contains(&kind) => self.picker_removed(id),
            _ if Kind::by_name(kind).is_some() => {
                if let Some(mark) = self.marks.remove(id) {
                    self.draw_lines(&mark.map);
                }
            }
            _ => {}
        }
    }

    fn message(&mut self, kind: &str, target: &str, props: &[Prop]) {
        if kind == "release" {
            let changes = self.maps.iter_mut().filter_map(|(key, shown)| {
                let change = shown.view.map.release(target, props)?;
                Some((key.clone(), change))
            });
            if let Some((key, change)) = changes.collect::<Vec<_>>().pop() {
                self.changed(&key, change);
            }
            return;
        }
        let Some(shown) = self.maps.get_mut(target) else {
            return self.picker_message(kind, target, props);
        };
        match kind {
            "show-place" => {
                if let Some(place) = marks::place(props) {
                    shown.view.show_place(place, props);
                }
            }
            "fit" => {
                let places = match get(props, "points") {
                    Some(points) => marks::points(points),
                    // All that is on it
                    None => {
                        let on_it = self.marks.values().filter(|m| m.map == target);
                        on_it.flat_map(Mark::places).collect()
                    }
                };
                let around = number(props, "padding").unwrap_or(40.0).clamp(0.0, 1000.0);
                shown.view.fit(&places, around);
            }
            "focus" => {
                let (id, seat) = (shown.view.id("root"), get(props, "seat"));
                self.out
                    .page(|page| page.focus(&id, seat.unwrap_or_default()));
            }
            _ => {}
        }
    }

    fn answered(&mut self, kind: &str, seq: u64, props: &[Prop]) {
        if let Some(app) = self.measures.remove(&seq) {
            return self.open_beside(&app, props);
        }
        match kind {
            "frame" => {
                let time = number(props, "time");
                let mut maps = self.maps.iter_mut();
                let found = maps.find_map(|(k, s)| s.view.map.learn_frame(seq, time).then_some(k));
                // Without a compositor, there is nobody to draw for. With the next one, it gets a size again.
                if let Some(key) = found.cloned()
                    && !has(props, "error")
                {
                    self.draw_map(&key);
                }
            }
            "buffer-formats" => {
                for shown in self.maps.values_mut() {
                    if shown.view.map.learn_formats(seq, props) {
                        break;
                    }
                }
            }
            _ => {}
        }
    }

    fn learn_setting(&mut self, key: &str, value: &str) {
        self.waits_for.retain(|k| *k != key);
        if key == "vector-tiles" {
            self.maps.values_mut().for_each(|s| s.view.map.try_again());
        }
        if !self.sources.learn(key, value) {
            match key {
                "search-allowed" => value.clone_into(&mut self.allowed),
                "wheel" => self.common.wheel_zooms = value == "zoom",
                "units" => self.common.is_imperial = value == "imperial",
                _ => return,
            }
        }
        if self.waits_for.is_empty() {
            self.know_settings();
        }
    }

    /// All settings are known, or nobody has any.
    fn know_settings(&mut self) {
        self.waits_for.clear();
        self.common.sources = Some(self.sources.clone());
        self.use_common();
        self.redraw_pickers();
        // It may be allowed now.
        self.go_on();
    }

    fn learn_appearance(&mut self, new: Vec<Prop>, is_all: bool) {
        match is_all {
            true => self.appearance = new,
            false => props::patch(&mut self.appearance, new),
        }
        self.common.palette.is_dark = get(&self.appearance, "color-scheme") != Some("light");
        self.common.has_motion = !has(&self.appearance, "reduced-motion");
        self.use_common();
    }

    fn learn_language(&mut self) {
        self.language = search::language();
        self.common.languages = search::own_languages(&self.language);
        self.use_common();
        self.redraw_pickers();
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                if kind == RequestKind::Expand {
                    let object = targets.first().map(|t| t.to_string()).unwrap_or_default();
                    return self.expand(seq, &object, &props);
                }
                let error = [val("error", "unhandled")];
                self.out.batch(|em| em.response(kind.as_str(), seq, &error));
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let (is_handled, is_held) = self.event(kind.as_str(), &id, &props);
                let mut answer = vec![val("handled", is_handled.to_string())];
                answer.extend(is_held.then(|| val("capture", "true")));
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } => self.message(kind.as_str(), &target, &props),
            Command::Response {
                kind, seq, props, ..
            } => self.answered(kind.as_str(), seq, &props),
            Command::Upsert { kind, props, .. } if kind == "appearance" => {
                self.learn_appearance(props, true);
            }
            Command::Patch { kind, props, .. } if kind == "appearance" => {
                self.learn_appearance(props, false);
            }
            Command::Upsert { kind, id, props } | Command::Patch { kind, id, props } => {
                match &*kind {
                    "window-info" => self.windows.heard(&id, &props),
                    "opener" => self.opener = Some(id.to_string()),
                    "theme" if self.common.palette.learn(&props) => self.use_common(),
                    _ => {}
                }
            }
            Command::Destroy { kind, id } => self.removed(&kind, &id),
            _ => {}
        }
    }

    fn input(&mut self, input: Input) -> bool {
        match input {
            Input::Commands(commands) => {
                if byo_kit::formats::is_new(&commands) {
                    self.learn_language();
                }
                commands.into_iter().for_each(|c| self.command(c));
            }
            Input::News(number, news) => {
                self.learn(number, |shown| shown.view.map.learn(news));
            }
            Input::Painted(number, painted) => {
                self.learn(number, |shown| shown.view.map.learn_painted(painted));
            }
            Input::Skyline(number, picture) => {
                self.learn(number, |shown| shown.view.map.learn_skyline(picture));
            }
            Input::Stage(number, news) => self.learn_stage(number, news),
            Input::Answer(answer) => self.answer(answer),
            Input::Located(found) => self.located(found),
            Input::End => return false,
        }
        true
    }

    fn learn(&mut self, number: u64, f: impl FnOnce(&mut Shown) -> Change) {
        if let Some((key, shown)) = self.map_by_number(number) {
            let change = f(shown);
            self.changed(&key, change);
        }
    }

    fn learn_stage(&mut self, number: u64, news: stage::News) {
        let found = self.maps.iter_mut().find(|(_, s)| s.number == number);
        let Some((key, shown)) = found.map(|(key, shown)| (key.clone(), shown)) else {
            return;
        };
        let mut page = Page::new(());
        let change = shown.view.map.learn_stage(news, &mut page);
        if change == Change::Front {
            // What is in front of it changes together with it.
            shown.view.front(&self.common, &mut page);
            move_marks(&key, &shown.view, &mut self.marks, &mut page);
            page.send(&self.out);
            shown.view.map.ask_frame();
        }
        self.changed(&key, change);
    }
}

/// Until the input ends
pub fn run(io: Io, _args: Vec<String>) -> i32 {
    let (sender, inputs) = mpsc::channel();
    let threads = Threads {
        sender: sender.clone(),
        loader: Loader::new(Some(cache::folder()), |_| ()),
        painters: Painters::new(painters::count(), |_| ()),
        devices: Devices::default(),
    };
    let tell = sender.clone();
    let web = search::start(move |answer| drop(tell.send(Input::Answer(answer))));
    let out = SharedOut::new(io.output);
    let mut places = Places::new(out, Box::new(threads), web, Saved::load(saved::folder()));
    std::thread::spawn(move || {
        byo_kit::input::read_from(io.input, |commands| {
            drop(sender.send(Input::Commands(commands)));
        });
        let _ = sender.send(Input::End);
    });
    loop {
        let input = match places.waits_for.is_empty() {
            true => inputs.recv().map_err(RecvTimeoutError::from),
            false => inputs.recv_timeout(PATIENCE),
        };
        match input {
            Ok(input) => {
                if !places.input(input) {
                    return 0;
                }
            }
            Err(RecvTimeoutError::Timeout) => places.know_settings(),
            Err(RecvTimeoutError::Disconnected) => return 0,
        }
    }
}

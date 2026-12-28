//! Maps of OpenStreetMap. See MAPS.md for what is sent to whom.

mod cache;
mod canvas;
mod consent;
mod draw;
mod follow;
mod geo;
mod gpu;
mod handover;
mod labels;
mod line;
mod loader;
mod locate;
mod mesh;
mod motion;
mod mvt;
mod paint;
mod painters;
mod panel;
mod saved;
mod settings;
mod shapes;
mod skyline;
mod solid;
mod stage;
mod style;
mod tiles;
mod web;

use std::cell::Cell;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::Prop;
use byo::protocol::Command;
use byo_kit::device;
use byo_kit::icons::Picture;
use byo_kit::keys::is_shortcut;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, has, number};
use byo_kit::settings::{Heard, Settings};

use canvas::Canvas;
use consent::{About, Consent, Service};
use draw::{Look, Pin, Row};
use follow::{Position, Way};
use geo::{Area, Camera, Place, Wanted};
use gpu::Shot;
use handover::Formats;
use labels::{Labels, Wanted as WantedLabels};
use loader::{Content, Kind, Loader, News, Server};
use motion::{Mover, Spin};
use paint::{Look as Drawing, Part};
use painters::{Painted, Painters};
use panel::{Level, Pull};
use saved::Saved;
use skyline::Skyline;
use solid::Scene;
use stage::{Drawn, Renderer, Stage};
use style::{Points, Theme};
use web::{Mode, Question, Route, Spot};

const APP: &str = "org.byo.Maps";
const DOMAIN: &str = "maps";
const COPYRIGHT: &str = "https://www.openstreetmap.org/copyright";
const FIX: &str = "https://www.openstreetmap.org/fixthemap";

/// Who is asked for what, unless someone has set something else
const SETTINGS: [(&str, &str); 7] = [
    ("vector-tiles", "https://tiles.openfreemap.org/planet"),
    (
        "vector-tiles-credit",
        "OpenFreeMap © OpenMapTiles © OpenStreetMap contributors",
    ),
    ("tiles", "https://tile.openstreetmap.org/{z}/{x}/{y}.png"),
    ("tiles-credit", "© OpenStreetMap contributors"),
    ("tiles-max-zoom", "19"),
    ("search", "https://nominatim.openstreetmap.org"),
    (
        "routes",
        "https://routing.openstreetmap.de/routed-{mode}/route/v1/driving",
    ),
];

/// The settings without which nobody knows where to get the map
const SOURCES: [&str; 3] = ["style", "vector-tiles", "tiles"];
/// What we draw ourselves can be looked at closer than pictures.
const CLOSEST: f64 = 20.0;
const INSTEAD: &str = "The standard map isn’t available, so the classic map is shown";
/// How close to look at a place that has no size
const CLOSE: f64 = 16.0;
/// How far the pointer may move for a click, in pixels
const STILL: f64 = 4.0;
/// How far from a pin counts
const NEAR: f64 = 16.0;
/// How many favorites the map shows at once
const PINS: usize = 60;
const STEP: f64 = 80.0;
/// How far keys and menus turn and tilt the map, in degrees
const TURN: f64 = 15.0;
const TILT: f64 = 10.0;
/// How far the button for it does
const LEAN: f64 = 50.0;
/// The color of a route until we know the one that people have chosen
const ACCENT: [u8; 3] = [0x3b, 0x82, 0xf6];
const HERE: &str = "Current Location";
/// How many places a route can have
const STOPS: usize = 8;
/// Further from the route than this, in meters, something is wrong.
const ASTRAY: f64 = 50.0;
/// If a position is less exact than this, it says nothing about which step comes next.
const VAGUE: f64 = 150.0;
/// If the settings don't say anything for this long, nobody does.
const PATIENCE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Shelf {
    Favorites,
    Recent,
}

impl Shelf {
    fn name(self) -> &'static str {
        match self {
            Self::Favorites => "favorites",
            Self::Recent => "recent",
        }
    }
}

/// What someone wants to know from a server. It waits until they have agreed that it is sent.
#[derive(Debug, Clone, PartialEq)]
enum Wish {
    /// For an end of a route, or to look at it
    Search {
        text: String,
        end: Option<usize>,
    },
    What(Place),
    Route,
}

/// What an answer is about
#[derive(Debug, Clone, Copy, PartialEq)]
enum Asked {
    /// For an end of a route, or to look at it
    Search(Option<usize>),
    What(Place),
    Route,
}

enum Input {
    Commands(Vec<Command>),
    News(News),
    Painted(Painted),
    Skyline(io::Result<skyline::Picture>),
    Stage(stage::News),
    Answer(web::Answer),
    Located(Result<locate::Found, String>),
    /// The same while someone follows directions
    Moved(Result<locate::Found, String>),
    End,
}

struct Maps {
    out: SharedOut,
    path: Option<PathBuf>,
    loader: Loader,
    painters: Painters,
    web: Sender<Question>,
    /// Finds out where the computer is, if someone asks.
    locate: Box<dyn Fn(locate::Wanted)>,
    language: String,
    began: Instant,

    mover: Mover,
    canvas: Canvas,
    skyline: Skyline,
    /// The same with a GPU, instead of both
    stage: Stage,
    accent: [u8; 3],
    labels: Labels,
    /// The number of the tiles that are wanted now, and that of the pictures made from them
    generation: u64,
    drawing: u64,
    /// How many pixels of the screen one is
    scale: f64,
    /// The usual map can't be reached, so the classic one is shown.
    falls_back: bool,
    /// Whether it was asked when the next frame is
    waits: bool,
    requests: u64,
    /// Where the pointer was pressed, if it hasn't moved since
    pressed: Option<(f64, f64)>,
    /// Where that was last. Buttons in front of the map don't count.
    last_press: Option<(f64, f64)>,
    /// Someone holds the compass.
    spin: Option<Spin>,
    /// The menu comes when the button is released, unless the map was turned with it.
    opens_popup: bool,
    /// What the menu is about
    point: Option<Place>,

    saved: Saved,
    shelf: Shelf,
    results: Option<Vec<Spot>>,
    /// The end of a route that the results are for
    asks_end: Option<usize>,
    chosen: Option<Spot>,
    is_routing: bool,
    /// The start, the stops and the destination, at least two
    ends: Vec<Option<Spot>>,
    /// What they are called in the panel, where people can put them into another order
    end_ids: Vec<usize>,
    last_end_id: usize,
    mode: Mode,
    /// Several ways to get there, and which one is shown
    routes: Vec<Route>,
    picked: usize,
    /// The places that they go through, and those that were asked about last
    went: Vec<Spot>,
    asks_about: Vec<Spot>,
    way: Option<Way>,
    /// One step after the other is shown.
    is_following: bool,
    position: Option<Position>,
    /// What should be asked, as soon as that is allowed
    wish: Option<Wish>,
    consent: Option<Consent>,
    /// What is in the search field, from someone or a link
    typed: Option<String>,
    asked: Option<(u64, Asked)>,
    /// How that goes
    note: String,
    /// What is wrong with the map
    trouble: String,
    here: Option<locate::Found>,
    is_locating: bool,
    copied: Option<String>,
    opener: Option<String>,
    /// Nothing is left to do.
    is_over: bool,

    /// The settings that nothing was heard about yet. Before that, nobody knows whom to ask, and
    /// whether that is allowed.
    waits_for: Vec<&'static str>,
    /// Where the pictures of the classic map are, who has made them, and how close they go
    server: String,
    credit: String,
    classic_most: f64,
    /// The same for the data of the map that we draw
    shapes_server: String,
    shapes_credit: String,
    search_server: String,
    route_server: String,
    /// `auto`, `always` or `never`
    dark: String,
    is_dark: bool,
    wheel_zooms: bool,
    is_imperial: bool,

    width: f64,
    is_side_hidden: bool,
    is_phone: bool,
    /// How far the panel is pulled up in a narrow window
    level: Level,
    pull: Option<Pull>,
    /// How high the panel with the list is
    side_height: f64,
    /// Without what it is while nobody can see it
    side_width: f64,
    /// The same for the toolbar
    bar_height: f64,
    is_fullscreen: bool,
    selected: Option<usize>,
    range: (usize, usize),
    /// What the list and the views around the map were told last
    list: Option<(usize, Option<usize>)>,
    look: Option<draw::Shape>,
    settings: Settings,
    bar: Parts,
    top: Parts,
    items: Parts,
    titles: Parts,
    pins: Parts,
    over: Parts,
    compass: Parts,
}

impl Maps {
    fn new(
        out: SharedOut,
        path: Option<PathBuf>,
        loader: Loader,
        painters: Painters,
        web: Sender<Question>,
        locate: impl Fn(locate::Wanted) + 'static,
    ) -> Self {
        let saved = path.as_deref().map(Saved::load).unwrap_or_default();
        let default = |key: &str| {
            let found = SETTINGS.iter().find(|(k, _)| *k == key);
            found
                .map(|(_, value)| (*value).to_owned())
                .unwrap_or_default()
        };
        out.batch(|em| {
            em.observe_many(&["appearance", "opener", "theme"])?;
            for (key, value) in SETTINGS {
                let props = [
                    val("domain", DOMAIN),
                    val("key", key),
                    val("default", value),
                ];
                em.upsert("setting", &format!("opt-{key}"), &props)?;
            }
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let settings = Settings::new(DOMAIN, APP, "Maps", &settings::CARDS);
        settings.start(&out);
        let services = [Service::Search, Service::Routes].map(Service::key);
        let waits_for = SETTINGS.iter().map(|(key, _)| *key).chain(services);
        let waits_for = waits_for.chain(["style"]);
        let waits_for = waits_for.collect();
        let mut maps = Self {
            out,
            path,
            loader,
            painters,
            web,
            locate: Box::new(locate),
            language: web::language(),
            began: Instant::now(),
            mover: Mover::new(saved::start(&saved)),
            canvas: Canvas::default(),
            skyline: Skyline::default(),
            stage: Stage::default(),
            accent: ACCENT,
            labels: Labels::default(),
            generation: 0,
            drawing: 0,
            scale: 1.0,
            falls_back: false,
            waits: false,
            requests: 0,
            pressed: None,
            last_press: None,
            spin: None,
            opens_popup: false,
            point: None,
            saved,
            shelf: Shelf::Favorites,
            results: None,
            asks_end: None,
            chosen: None,
            is_routing: false,
            ends: vec![None, None],
            end_ids: Vec::new(),
            last_end_id: 0,
            mode: Mode::default(),
            routes: Vec::new(),
            picked: 0,
            went: Vec::new(),
            asks_about: Vec::new(),
            way: None,
            is_following: false,
            position: None,
            wish: None,
            consent: None,
            typed: None,
            asked: None,
            note: String::new(),
            trouble: String::new(),
            here: None,
            is_locating: false,
            copied: None,
            opener: None,
            is_over: false,
            waits_for,
            server: default("tiles"),
            credit: default("tiles-credit"),
            classic_most: 19.0,
            shapes_server: default("vector-tiles"),
            shapes_credit: default("vector-tiles-credit"),
            search_server: default("search"),
            route_server: default("routes"),
            dark: settings.get("dark-map").to_owned(),
            is_dark: true,
            wheel_zooms: false,
            is_imperial: false,
            width: 0.0,
            is_side_hidden: false,
            is_phone: false,
            level: Level::default(),
            pull: None,
            side_height: 0.0,
            side_width: 0.0,
            bar_height: 0.0,
            is_fullscreen: false,
            selected: None,
            range: (0, 0),
            list: None,
            look: None,
            settings,
            bar: Parts::default(),
            top: Parts::default(),
            items: Parts::default(),
            titles: Parts::default(),
            pins: Parts::default(),
            over: Parts::default(),
            compass: Parts::default(),
        };
        maps.offer(Service::Search);
        maps.offer(Service::Routes);
        maps.page(draw::window);
        maps.draw();
        maps
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&self.out);
    }

    fn now(&self) -> f64 {
        self.began.elapsed().as_secs_f64()
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    fn is_favorite(&self) -> bool {
        let chosen = self.chosen.as_ref();
        chosen.is_some_and(|s| self.saved.favorite(s.place).is_some())
    }

    fn shelf(&self) -> &[Spot] {
        match self.shelf {
            Shelf::Favorites => &self.saved.favorites,
            Shelf::Recent => &self.saved.recent,
        }
    }

    /// The places in the list, if it has places
    fn spots(&self) -> &[Spot] {
        match &self.results {
            Some(results) => results,
            None if self.is_routing || self.chosen.is_some() => &[],
            None => self.shelf(),
        }
    }

    fn steps(&self) -> &[web::Step] {
        let is_shown = self.is_routing && self.results.is_none();
        match self.route().filter(|_| is_shown) {
            Some(route) => &route.steps,
            None => &[],
        }
    }

    fn route(&self) -> Option<&Route> {
        self.routes.get(self.picked)
    }

    /// The step that is shown while following, with its place in the list
    fn step(&self) -> Option<(usize, &web::Step)> {
        let i = self.selected.unwrap_or(0);
        Some((i, self.route()?.steps.get(i)?))
    }

    fn rows(&self) -> Vec<Row> {
        let icon = match (&self.results, self.shelf) {
            (Some(_), _) => "sf:mappin.and.ellipse fd:mark-location",
            (None, Shelf::Favorites) => "sf:star fd:starred",
            (None, Shelf::Recent) => "sf:clock fd:document-open-recent",
        };
        let spots = self.spots().iter().map(|spot| Row {
            icon,
            title: spot.name.clone(),
            detail: spot.detail.clone(),
        });
        let steps = self.steps().iter().map(|step| Row {
            icon: step.icon,
            title: step.text.clone(),
            detail: match step.length < 1.0 {
                true => String::new(),
                false => format!("Then {}", geo::distance(step.length, self.is_imperial)),
            },
        });
        spots.chain(steps).collect()
    }

    // -- Drawing ----------------------------------------------------------------

    /// How much of the map is covered at the top, right, bottom and left
    fn cover(&self) -> [f64; 4] {
        let bottom = match !self.is_side_hidden && self.is_narrow() {
            // After the window got narrow, it takes a moment until this is known.
            true => self.resting_height().min(self.mover.size.1 * 0.75),
            false => 0.0,
        };
        [self.bar_height, 0.0, bottom, 0.0]
    }

    /// What is in the panel matters now.
    fn show_side(&mut self) {
        self.is_side_hidden = false;
        self.raise();
    }

    fn set_phone(&mut self, is_phone: bool) {
        if std::mem::replace(&mut self.is_phone, is_phone) == is_phone {
            return;
        }
        if is_phone {
            // The map is what matters, and there is no button to get the panel back.
            self.is_side_hidden = false;
            let is_busy = self.chosen.is_some() || self.results.is_some() || self.is_routing;
            self.level = if is_busy { Level::Half } else { Level::Low };
        }
    }

    fn is_map_dark(&self) -> bool {
        match self.dark.as_str() {
            "always" => true,
            "never" => false,
            _ => self.is_dark,
        }
    }

    /// Whether the map is made of pictures from a server, and not drawn here
    fn is_classic(&self) -> bool {
        self.falls_back || self.settings.get("style") == "classic"
    }

    fn theme(&self) -> Theme {
        Theme {
            is_dark: self.is_map_dark(),
            is_quiet: self.settings.get("style") == "quiet",
        }
    }

    /// Who has made the map
    fn credit(&self) -> &str {
        match self.is_classic() {
            true => &self.credit,
            false => &self.shapes_credit,
        }
    }

    /// Whether the settings have said where to get tiles. Until then, nobody is asked, as it could be the
    /// wrong one.
    fn knows_server(&self) -> bool {
        !SOURCES.iter().any(|key| self.waits_for.contains(key))
    }

    fn draw(&mut self) {
        while self.end_ids.len() < self.ends.len() {
            let id = self.new_end_id();
            self.end_ids.push(id);
        }
        self.end_ids.truncate(self.ends.len());
        self.mover.cover(self.cover());
        let mut page = Page::new(());
        draw::all(self, &mut page);
        page.send(&self.out);
        self.draw_map();
    }

    /// The camera for what is on the screen, and how large the window is there. With a GPU, it is a bit behind.
    fn view(&self) -> (Camera, (f64, f64)) {
        let now = (self.mover.camera, self.mover.size);
        self.stage.shown().unwrap_or(now)
    }

    fn pins_now(&self) -> Vec<Pin> {
        let (camera, size) = self.view();
        let mut pins = Vec::new();
        let mut add = |id: String, place: Place, look: Look| {
            let at = camera.to_screen_near(place.point(), size);
            let around = -40.0;
            let is_there = |at: f64, size: f64| at > around && at < size - around;
            if is_there(at.0, size.0) && is_there(at.1, size.1) {
                pins.push(Pin { id, at, look });
            }
        };
        if let Some(here) = self.here {
            let radius = here.accuracy / camera.meters();
            // If that is all of the window, it doesn't help.
            let radius = if radius > size.0.max(size.1) {
                0.0
            } else {
                radius
            };
            let look = Look::Here(radius.max(8.0));
            add("here".into(), here.place, look);
        }
        let chosen = self.chosen.as_ref();
        for (i, spot) in self.saved.favorites.iter().enumerate() {
            if chosen.is_none_or(|c| c.place != spot.place) {
                add(format!("star{i}"), spot.place, Look::Favorite);
            }
        }
        for (i, spot) in self.results.iter().flatten().enumerate() {
            let label = Look::Label((i + 1).to_string());
            add(format!("found{i}"), spot.place, label);
        }
        if self.is_routing {
            if let Some((_, step)) = self.step().filter(|_| self.selected.is_some()) {
                add("step".into(), step.place, Look::Step);
            }
            for (end, name) in self.ends.iter().zip('A'..) {
                if let Some(end) = end {
                    add(format!("end{name}"), end.place, Look::Label(name.into()));
                }
            }
        }
        if let Some(chosen) = chosen {
            add("chosen".into(), chosen.place, Look::Chosen);
        }
        // The most important ones are last.
        let many = pins.len().saturating_sub(PINS);
        pins.drain(..many);
        pins
    }

    /// Everything that moves with the map
    fn draw_map(&mut self) {
        let size = self.mover.size;
        if size.0 < 1.0 || size.1 < 1.0 {
            return;
        }
        let most = self.mover.most as u8;
        let mut page = Page::new(());
        if self.stage.is_on() {
            // Without a picture, there is nothing that they could be in front of.
            if self.stage.shown().is_some() {
                self.draw_front(&mut page);
            }
        } else {
            self.canvas.draw(&self.mover.camera, size, most, &mut page);
            self.draw_skyline(most, &mut page);
            self.draw_front(&mut page);
        }
        page.send(&self.out);
        // Otherwise, the next frame is for what is new.
        if self.stage.is_on() && !self.waits {
            self.want_scene();
        }
        self.forget_pictures();
        if self.knows_server() {
            let wanted = tiles::seen(&self.mover.goal(), size, 0.0, most);
            self.want(wanted.into_iter().map(tiles::Tile::wrapped).collect());
        }
        if self.mover.goes_on() && !self.stage.is_drawing() {
            self.ask_frame();
        }
    }

    /// Whatever is in front of the map and moves with it
    fn draw_front(&mut self, page: &mut Page) {
        self.draw_labels(page);
        let pins = draw::pins(&self.pins_now());
        self.pins.update("pins", pins, page);
        let over = draw::over(self);
        self.over.update("over", over, page);
        let compass = draw::compass(self);
        self.compass.update("compass", compass, page);
    }

    /// Have us told when the next one is.
    fn ask_frame(&mut self) {
        if self.waits {
            return;
        }
        self.waits = true;
        self.requests += 1;
        let (seq, none) = (self.requests, [] as [Prop; 0]);
        self.out.batch(|em| em.request("frame", seq, "map", &none));
    }

    /// Those that take too much memory
    fn forget_pictures(&mut self) {
        let is_classic = self.is_classic();
        for (tile, part) in self.stage.forget() {
            match is_classic {
                true => self.loader.forget(tile),
                false => self.painters.forget(tile, part),
            }
        }
        for (tile, part, image) in self.canvas.forget() {
            match is_classic {
                true => self.loader.forget(tile),
                false => self.painters.forget(tile, part),
            }
            if let Some(image) = image {
                self.out.lock().forget(image);
            }
        }
    }

    // With a GPU

    /// Find out what the compositor can use. With the answer, the GPU is prepared.
    fn use_stage(&mut self, stage: Stage) {
        self.stage = stage;
        if self.stage.waits() {
            self.requests += 1;
            let (seq, none) = (self.requests, [] as [Prop; 0]);
            self.out
                .batch(|em| em.request("buffer-formats", seq, "map", &none));
        }
    }

    fn want_scene(&mut self) {
        let has_houses = !self.is_classic() && self.settings.is("buildings");
        let shot = Shot {
            camera: self.mover.camera,
            size: self.mover.size,
            scale: self.scale,
            theme: self.theme(),
            accent: self.accent,
            has_heights: has_houses && self.settings.is("buildings-3d"),
            is_slanted: !self.mover.has_motion,
            ground: Vec::new(),
            walls: Vec::new(),
            version: 0,
        };
        self.stage.want(shot, self.mover.most as u8, has_houses);
    }

    fn learn_stage(&mut self, news: stage::News) {
        match news {
            stage::News::Failed(error) => self.stop_stage(&error),
            // It may be late.
            _ if !self.stage.is_on() => {}
            stage::News::Ready => {
                self.mover.can_turn = true;
                self.draw();
            }
            stage::News::Drawn(drawn) => self.show_drawn(&drawn),
        }
    }

    /// What is in front of it changes together with it.
    fn show_drawn(&mut self, drawn: &Drawn) {
        let mut page = Page::new(());
        self.stage.show(drawn, &mut page);
        self.draw_front(&mut page);
        page.send(&self.out);
        self.ask_frame();
    }

    /// Go on without a GPU.
    fn stop_stage(&mut self, error: &str) {
        if !self.stage.is_on() {
            return;
        }
        tracing::info!("the map is drawn without a GPU: {error}");
        let mut page = Page::new(());
        self.stage.stop(&mut page);
        page.send(&self.out);
        self.mover.flatten();
        self.painters.forget_all();
        if self.is_classic() {
            self.loader.forget_all();
        }
        self.use_server();
        self.draw();
    }

    /// Houses with walls. The flat ones are shown wherever there are none yet.
    fn draw_skyline(&mut self, most: u8, page: &mut Page) {
        let (camera, size) = (self.mover.camera, self.mover.size);
        let has_walls = self.settings.is("buildings") && self.settings.is("buildings-3d");
        let scene = Scene {
            camera,
            size,
            middle: self.mover.middle(),
            scale: self.scale,
            theme: self.theme(),
            is_slanted: !self.mover.has_motion,
        };
        let job = match has_walls && !self.is_classic() {
            true => skyline::Job::new(scene, most, |tile| self.painters.get(tile)),
            false => None,
        };
        self.skyline.want(job);
        let covers_all = self.skyline.draw(&camera, size, page);
        self.canvas.hide_flat(covers_all, page);
    }

    fn draw_labels(&mut self, page: &mut Page) {
        if self.is_classic() {
            return self.labels.clear(page);
        }
        let wanted = WantedLabels {
            theme: self.theme(),
            names: self.settings.is("labels"),
            points: Points::by_name(self.settings.get("points")),
            is_still: !self.mover.has_motion,
        };
        let (camera, size) = self.view();
        let most = self.mover.most as u8;
        let data = |tile| self.painters.get(tile);
        self.labels.draw(&camera, size, most, wanted, data, page);
    }

    /// Have these loaded, and drawn if they aren't pictures already.
    fn want(&self, tiles: Vec<tiles::Tile>) {
        if self.is_classic() {
            return self.loader.want(tiles);
        }
        let mut sources = Vec::new();
        for source in tiles.iter().map(|t| t.source()) {
            if !sources.contains(&source) {
                sources.push(source);
            }
        }
        for gone in self.painters.want(tiles) {
            self.loader.forget(gone);
        }
        self.loader.want(sources);
    }

    /// Get the map from where the settings say, and have it look like they say.
    fn use_server(&mut self) {
        if !self.knows_server() {
            return;
        }
        let (is_classic, theme) = (self.is_classic(), self.theme());
        let most = if is_classic {
            self.classic_most
        } else {
            CLOSEST
        };
        if most != self.mover.most {
            self.mover.most = most;
            self.mover.resize(self.mover.size);
        }
        let has_houses = !is_classic && self.settings.is("buildings");
        self.canvas.show_houses(has_houses);
        let houses = match self.stage.is_on() {
            true => Part::Walls,
            false => Part::Houses,
        };
        self.painters.show_houses(has_houses.then_some(houses));
        let server = match is_classic {
            true => Server {
                url: self.server.clone(),
                kind: Kind::Pictures {
                    is_dark: theme.is_dark,
                },
            },
            false => Server {
                url: self.shapes_server.clone(),
                kind: Kind::Shapes {
                    languages: web::own_languages(&self.language),
                },
            },
        };
        let generation = self.loader.use_server(server);
        let is_other = generation != self.generation;
        if is_other {
            self.generation = generation;
            self.painters.clear();
            self.labels.refresh();
            self.trouble.clear();
        }
        let drawing = self.painters.use_look(Drawing {
            theme,
            scale: self.scale as f32,
        });
        let is_redrawn = drawing != self.drawing && !is_classic;
        self.drawing = drawing;
        let images = match (is_other, is_redrawn) {
            (true, _) => {
                self.stage.clear();
                self.canvas.clear()
            }
            (false, true) => {
                self.stage.clear_unseen();
                self.canvas.clear_unseen()
            }
            (false, false) => return,
        };
        self.draw_map();
        for image in images {
            self.out.lock().forget(image);
        }
    }

    fn learn(&mut self, news: News) {
        match news {
            News::Tile {
                tile,
                generation,
                content,
            } => {
                if generation != self.generation {
                    return;
                }
                match content {
                    Some(Content::Picture(picture)) => {
                        self.learn_picture(tile, Part::Ground, Some(picture));
                    }
                    Some(Content::Shapes(shapes)) => {
                        self.painters.put(tile, shapes);
                        self.labels.refresh();
                        self.draw_map();
                    }
                    None if self.is_classic() => self.learn_picture(tile, Part::Ground, None),
                    None => {}
                }
            }
            News::Trouble {
                text,
                generation,
                is_lasting,
            } => {
                if generation != self.generation {
                    return;
                }
                let gives_up = is_lasting && !self.is_classic();
                if gives_up {
                    self.falls_back = true;
                    self.use_server();
                }
                let is_instead = gives_up || self.falls_back && text.is_empty();
                self.trouble = if is_instead { INSTEAD } else { text }.to_owned();
                self.draw();
            }
        }
    }

    fn learn_painted(&mut self, painted: Painted) {
        if painted.generation != self.drawing || self.is_classic() {
            return;
        }
        match painted.walls {
            Some(walls) if self.stage.is_on() => {
                self.stage.put_houses(painted.tile, walls);
                self.draw_map();
            }
            Some(_) => {}
            None => self.learn_picture(painted.tile, painted.part, painted.picture),
        }
    }

    fn learn_skyline(&mut self, picture: io::Result<skyline::Picture>) {
        self.skyline.learn(picture);
        // Otherwise, the next frame shows it.
        if !self.waits {
            self.draw_map();
        }
    }

    fn learn_picture(&mut self, tile: tiles::Tile, part: Part, picture: Option<Picture>) {
        if self.stage.is_on() {
            self.stage.put_picture(tile, picture);
            return self.draw_map();
        }
        let image = picture.map(|p| (self.out.lock().upload(&p), p.rgba.len()));
        let old = self.canvas.put(tile, part, image);
        self.draw_map();
        if let Some(old) = old {
            self.out.lock().forget(old);
        }
    }

    fn set(&mut self, key: &str, value: &str) {
        self.waits_for.retain(|k| *k != key);
        self.learn_setting(key, value);
        let services = [Service::Search, Service::Routes];
        let service = services
            .into_iter()
            .find(|s| key == s.key() || key == s.server_key());
        if let Some(service) = service {
            self.offer(service);
        }
        // It may be allowed now, or for another server than that in the question.
        if self.wish.is_some() && (service.is_some() || self.consent.is_none()) {
            self.go_on();
        }
    }

    fn learn_setting(&mut self, key: &str, value: &str) {
        match key {
            // Whoever changes these wants to see that, also if it didn't work before.
            "style" => self.falls_back = false,
            "vector-tiles" => {
                self.falls_back = false;
                value.clone_into(&mut self.shapes_server);
            }
            "vector-tiles-credit" => value.clone_into(&mut self.shapes_credit),
            "points" | "labels" | "buildings" | "buildings-3d" => {}
            "tiles" => value.clone_into(&mut self.server),
            "tiles-credit" => value.clone_into(&mut self.credit),
            "tiles-max-zoom" => {
                let most = value.parse::<f64>().ok().filter(|z| z.is_finite());
                let highest = f64::from(canvas::LEVELS - 1);
                self.classic_most = most.unwrap_or(19.0).round().clamp(1.0, highest);
            }
            "search" => value.clone_into(&mut self.search_server),
            "routes" => value.clone_into(&mut self.route_server),
            "dark-map" => value.clone_into(&mut self.dark),
            "wheel" => self.wheel_zooms = value == "zoom",
            "units" => self.is_imperial = value == "imperial",
            "cache-size" => {
                let most = value.parse::<u64>().unwrap_or(500).max(50);
                // The tests don't have one.
                if self.path.is_some() {
                    std::thread::spawn(move || cache::prune(&cache::folder(), most << 20));
                }
            }
            _ => return,
        }
        self.use_server();
        self.draw();
    }

    /// There are no settings.
    fn use_defaults(&mut self) {
        for (key, value) in SETTINGS {
            if self.waits_for.contains(&key) {
                self.set(key, value);
            }
        }
        for key in [Service::Search.key(), Service::Routes.key(), "style"] {
            let value = self.settings.get(key).to_owned();
            self.set(key, &value);
        }
    }

    /// Whether the settings may still say something that matters
    fn waits(&self) -> bool {
        !self.waits_for.is_empty()
    }

    // -- Asking others ------------------------------------------------------------

    /// The computer that is asked, if there is one
    fn host(&self, service: Service) -> Option<String> {
        web::host(match service {
            Service::Search => &self.search_server,
            Service::Routes => &self.route_server,
        })
    }

    /// That the settings can also allow it for the server that there is now
    fn offer(&mut self, service: Service) {
        let host = self.host(service);
        let host = host.as_deref().map(|h| (h, "Allowed"));
        self.settings.offer(service.key(), host, &self.out);
    }

    fn wants(&mut self, wish: Wish) {
        self.wish = Some(wish);
        self.go_on();
    }

    /// Nobody wants to know it any more.
    fn drop_wish(&mut self) {
        self.wish = None;
        self.close_consent();
    }

    fn close_consent(&mut self) {
        if self.consent.take().is_some() {
            self.page(|page| page.remove("app-window", consent::SHEET));
        }
    }

    /// Ask for what someone wants to know, or first whether that may be sent. This is the only place that
    /// sends anything about people.
    fn go_on(&mut self) {
        self.close_consent();
        if self.waits() {
            return;
        }
        let Some(wish) = self.wish.take() else {
            return;
        };
        let about = match &wish {
            Wish::Search { text, .. } => About::Text(text.clone(), self.view_area().is_some()),
            Wish::What(_) => About::Point,
            Wish::Route => About::Route(self.stops().len()),
        };
        let mut consent = Consent {
            host: String::new(),
            about,
            shows_more: false,
        };
        let Some(host) = self.host(consent.service()) else {
            self.note = "No server is set for this in the settings".into();
            return self.draw();
        };
        if self.settings.get(consent.service().key()) == host {
            return self.send(wish);
        }
        consent.host = host;
        self.page(|page| {
            consent.draw(page);
            page.focus(consent::BODY, "");
        });
        self.consent = Some(consent);
        self.wish = Some(wish);
    }

    fn send(&mut self, wish: Wish) {
        match wish {
            Wish::Search { text, end } => {
                self.chosen = None;
                self.asks_end = end;
                let area = self.view_area();
                let url = web::search_url(&self.search_server, &text, area, &self.language);
                self.ask(Asked::Search(end), url, "Searching…");
            }
            Wish::What(place) => {
                self.leave();
                let url = web::reverse_url(&self.search_server, place, &self.language);
                self.ask(Asked::What(place), url, "Searching…");
            }
            Wish::Route => {
                self.asks_about = self.stops();
                let places: Vec<Place> = self.asks_about.iter().map(|s| s.place).collect();
                if places.is_empty() {
                    return;
                }
                let url = web::route_url(&self.route_server, self.mode, &places);
                self.ask(Asked::Route, url, "Getting directions…");
            }
        }
    }

    fn agree(&mut self) {
        let Some(consent) = &self.consent else {
            return;
        };
        let (key, host) = (consent.service().key(), consent.host.clone());
        self.settings.set(key, &host, &self.out);
        // If there is another server now, it asks again.
        self.go_on();
    }

    fn refuse(&mut self) {
        self.drop_wish();
        self.note = "Nothing was sent".into();
        self.draw();
    }

    fn consent_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        match (id, kind) {
            (consent::YES, "press") => self.agree(),
            (consent::NO, "press") | (consent::SHEET, "close") => self.refuse(),
            (consent::MORE, "press") => {
                if let Some(consent) = &mut self.consent {
                    consent.shows_more = !consent.shows_more;
                    let consent = consent.clone();
                    self.page(|page| consent.draw(page));
                }
            }
            (consent::SHEET, "configure") => {
                if let (Some(width), Some(height)) = (get(props, "width"), get(props, "height")) {
                    let size = [val("width", width), val("height", height)];
                    self.page(|page| page.patch("app-window", consent::SHEET, &size));
                }
            }
            // Enter does nothing here, as it was just pressed for the search.
            (consent::BODY, "keydown") => match get(props, "key") {
                Some("Escape") => self.refuse(),
                _ => return false,
            },
            _ => return false,
        }
        true
    }

    // -- Places -----------------------------------------------------------------

    fn ask(&mut self, asked: Asked, url: String, note: &str) {
        self.requests += 1;
        let id = self.requests;
        self.asked = Some((id, asked));
        note.clone_into(&mut self.note);
        if self.web.send(Question { id, url }).is_err() {
            self.asked = None;
            self.note = "The request can’t be sent".into();
        }
        self.draw();
    }

    fn view_area(&self) -> Option<Area> {
        let size = self.mover.size;
        let corner = |at| self.mover.camera.to_world(at, size).place();
        let (from, to) = self.mover.corners();
        let area = Area {
            from: corner((from.0, to.1)),
            to: corner((to.0, from.1)),
        };
        // All of the world, or across the date line, says nothing.
        (area.from.lon < area.to.lon && self.mover.camera.zoom > 4.0).then_some(area)
    }

    /// Something that was typed, which can also be coordinates or a link
    fn search(&mut self, text: &str, end: Option<usize>) {
        let text = text.trim();
        if text.is_empty() {
            return self.clear_results();
        }
        let known = match geo::read_link(text) {
            Some(Wanted::Search(text)) => return self.search(&text, end),
            Some(Wanted::At(place, _)) => Some(place),
            None => geo::read_place(text),
        };
        if let Some(place) = known {
            // Nobody has to be asked for that.
            self.drop_wish();
            self.asked = None;
            self.chosen = None;
            self.asks_end = end;
            return self.found(vec![Spot::at(place)]);
        }
        let text = text.to_owned();
        self.wants(Wish::Search { text, end });
    }

    fn clear_results(&mut self) {
        self.results = None;
        self.asks_end = None;
        self.asked = None;
        self.note.clear();
        self.selected = None;
        self.draw();
    }

    fn found(&mut self, spots: Vec<Spot>) {
        self.selected = None;
        self.note.clear();
        if let [one] = &spots[..] {
            let one = one.clone();
            // It was looked for, so it is kept, as others are.
            self.results = Some(spots);
            return self.choose(one);
        }
        if spots.is_empty() {
            self.results = None;
            self.note = "No results".into();
            return self.draw();
        }
        self.raise();
        let places: Vec<Place> = spots.iter().map(|s| s.place).collect();
        self.results = Some(spots);
        if let Some(area) = Area::around(&places) {
            self.show(area);
        }
        self.draw();
    }

    fn show(&mut self, area: Area) {
        self.mover.show(area, CLOSE + 1.0);
    }

    fn show_spot(&mut self, spot: &Spot) {
        match spot.area {
            Some(area) => self.show(area),
            None => {
                let zoom = self.mover.camera.zoom.max(CLOSE);
                self.mover.look_at(Camera::at(spot.place, zoom));
            }
        }
    }

    /// One of the results, or of those that were kept
    fn choose(&mut self, spot: Spot) {
        if self.results.is_some() || self.asks_end.is_some() || self.shelf == Shelf::Recent {
            self.saved.add_recent(&spot);
            self.store();
        }
        if let Some(end) = self.asks_end.take() {
            self.results = None;
            self.selected = None;
            self.show_spot(&spot);
            if let Some(place) = self.ends.get_mut(end) {
                *place = Some(spot);
            }
            return self.find_route();
        }
        self.show_side();
        self.show_spot(&spot);
        self.chosen = Some(spot);
        // The others are still on the map, but not in the list.
        self.results = None;
        self.selected = None;
        self.note.clear();
        self.draw();
    }

    /// All places of the route that are known, or none if it has no start or no destination yet
    fn stops(&self) -> Vec<Spot> {
        match &self.ends[..] {
            [Some(_), .., Some(_)] => self.ends.iter().flatten().cloned().collect(),
            _ => Vec::new(),
        }
    }

    fn forget_routes(&mut self) {
        self.routes.clear();
        self.way = None;
        self.position = None;
        self.selected = None;
        self.set_line(Vec::new());
    }

    fn set_line(&mut self, line: Vec<geo::Point>) {
        self.stage.set_route(line.clone());
        self.canvas.set_line(line);
    }

    fn find_route(&mut self) {
        // While someone follows it, they need the old one until there is another.
        if !self.is_following {
            self.forget_routes();
        }
        self.asked = None;
        self.note.clear();
        match self.stops().is_empty() {
            true => self.drop_wish(),
            false => self.wants(Wish::Route),
        }
        self.draw();
    }

    /// Show one of the ways to get there.
    fn pick(&mut self, i: usize) {
        let Some(route) = self.routes.get(i) else {
            return;
        };
        let line = route.line.iter().map(|p| p.point()).collect();
        let area = Area::around(&route.line);
        self.way = Some(Way::new(route));
        self.set_line(line);
        self.picked = i;
        self.position = None;
        self.selected = None;
        match (self.is_following, self.here) {
            (true, Some(here)) => self.arrived(here),
            (true, None) => self.go_to_step(0),
            (false, _) => {
                if let Some(area) = area {
                    self.show(area);
                }
            }
        }
        self.draw();
    }

    /// With what is known about it already
    fn begin_route(&mut self) {
        if self.is_routing {
            return;
        }
        self.is_routing = true;
        self.show_side();
        self.drop_wish();
        self.results = None;
        self.asks_end = None;
        self.asked = None;
        self.selected = None;
        let here = self.here.map(|h| from_here(h.place));
        self.ends = vec![here, self.chosen.take()];
    }

    fn set_end(&mut self, end: usize, spot: Spot) {
        self.begin_route();
        self.asks_end = None;
        self.results = None;
        if let Some(place) = self.ends.get_mut(end) {
            *place = Some(spot);
        }
        self.find_route();
    }

    /// Change which places there are. It only has to be asked again if that makes a difference.
    fn change_ends(&mut self, change: impl FnOnce(&mut Vec<Option<Spot>>)) {
        let old = self.stops();
        change(&mut self.ends);
        // What was looked for may be for another one now.
        self.results = None;
        self.asks_end = None;
        match self.stops() == old {
            true => self.draw(),
            false => self.find_route(),
        }
    }

    fn new_end_id(&mut self) -> usize {
        self.last_end_id += 1;
        self.last_end_id - 1
    }

    /// Which of the places in the panel something is about, such as `stop-2`
    fn end_of(&self, id: &str) -> Option<usize> {
        let id: usize = id.rsplit_once('-')?.1.parse().ok()?;
        self.end_ids.iter().position(|i| *i == id)
    }

    fn drop_end(&mut self, at: usize) -> bool {
        let can = self.ends.len() > 2;
        if can {
            self.end_ids.remove(at);
            self.change_ends(|ends| drop(ends.remove(at)));
        }
        can
    }

    /// The places in the order that someone has put them into
    fn reorder_ends(&mut self, order: &str) -> bool {
        let order: Vec<usize> = order.lines().filter_map(|id| self.end_of(id)).collect();
        let mut all = order.clone();
        all.sort_unstable();
        let is_all = all.into_iter().eq(0..self.ends.len());
        if is_all {
            self.end_ids = order.iter().map(|at| self.end_ids[*at]).collect();
            self.change_ends(|ends| *ends = order.iter().map(|at| ends[*at].clone()).collect());
        }
        is_all
    }

    fn can_add_stop(&self) -> bool {
        self.is_routing && !self.is_following && self.ends.len() < STOPS
    }

    /// Another stop before the destination
    fn add_stop(&mut self, spot: Option<Spot>) -> bool {
        if !self.can_add_stop() {
            return false;
        }
        let id = self.new_end_id();
        self.end_ids.insert(self.ends.len() - 1, id);
        self.change_ends(|ends| ends.insert(ends.len() - 1, spot));
        true
    }

    // -- Following a route --------------------------------------------------------

    fn follow(&mut self) -> bool {
        if self.is_following {
            self.stop_following();
            return true;
        }
        if self.route().is_none_or(|r| r.steps.is_empty()) {
            return false;
        }
        self.results = None;
        self.asks_end = None;
        self.is_following = true;
        self.show_side();
        self.position = None;
        self.note.clear();
        (self.locate)(locate::Wanted::Follow);
        self.go_to_step(self.selected.unwrap_or(0));
        self.page(|page| page.focus("map", ""));
        true
    }

    fn stop_following(&mut self) {
        if std::mem::take(&mut self.is_following) {
            (self.locate)(locate::Wanted::Stop);
            self.position = None;
            self.note.clear();
            // They could be those of another route that never came.
            self.drop_wish();
            self.asked = None;
            self.ends = self.went.iter().cloned().map(Some).collect();
            self.draw();
        }
    }

    fn go_to_step(&mut self, i: usize) {
        let Some(place) = self.steps().get(i).map(|s| s.place) else {
            return;
        };
        self.selected = Some(i);
        let zoom = self.mover.camera.zoom.max(CLOSE);
        self.mover.look_at(Camera::at(place, zoom));
        self.draw();
    }

    /// To the next one or the one before, by hand
    fn turn_page(&mut self, is_next: bool) -> bool {
        let Some((i, _)) = self.step().filter(|_| self.is_following) else {
            return false;
        };
        match is_next {
            true => self.go_to_step(i + 1),
            false => self.go_to_step(i.saturating_sub(1)),
        }
        true
    }

    /// The system says where the computer is while someone follows a route.
    fn moved(&mut self, found: Result<locate::Found, String>) {
        if !self.is_following {
            return;
        }
        match found {
            Ok(found) => {
                // If someone looks at something else, the map stays there.
                let can_see = |place: Place| self.mover.shows(place.point());
                let goes_along =
                    found.accuracy <= VAGUE && self.here.is_none_or(|h| can_see(h.place));
                self.here = Some(found);
                self.arrived(found);
                if goes_along {
                    let zoom = self.mover.camera.zoom.max(CLOSE);
                    self.mover.look_at(Camera::at(found.place, zoom));
                }
            }
            Err(why) => {
                tracing::info!("no position to follow: {why}");
                self.note =
                    "Your location isn’t available. Use Next and Back to go through the steps."
                        .into();
            }
        }
        self.draw();
    }

    /// Whether that is too far from the route to say what comes next
    fn is_astray(&self, position: &Position) -> bool {
        let accuracy = self.here.map_or(0.0, |h| h.accuracy);
        position.away > ASTRAY.max(2.0 * accuracy)
    }

    /// Someone is here on the route now. A step that they look at stays until another one comes next.
    fn arrived(&mut self, found: locate::Found) {
        if found.accuracy > VAGUE {
            self.position = None;
            self.note = "Your location is only approximate".into();
            return;
        }
        let last = self.position;
        let along = last.map(|p| p.along);
        let way = self.way.as_ref();
        self.position = way.and_then(|w| w.locate(found.place, along));
        self.note.clear();
        let Some(now) = self.position else {
            return;
        };
        if self.is_astray(&now) {
            self.note = "You’re off the route".into();
            return;
        }
        if last.is_none_or(|l| l.next != now.next) {
            self.selected = Some(now.next);
        }
    }

    /// Another route from where they are, through the stops that are still to come
    fn again(&mut self) -> bool {
        let Some(here) = self.here.filter(|_| self.is_following) else {
            return false;
        };
        let leg = match (self.position, self.route()) {
            (Some(at), Some(route)) => route.steps.get(at.next).map(|s| s.leg),
            _ => self.step().map(|(_, s)| s.leg),
        };
        let rest = self.went.iter().skip(leg.unwrap_or(0) + 1).cloned();
        let ends = std::iter::once(from_here(here.place)).chain(rest);
        self.ends = ends.map(Some).collect();
        self.find_route();
        true
    }

    /// Back to where one was before. Returns whether there was something.
    fn back(&mut self) -> bool {
        self.drop_wish();
        if self.is_following {
            self.stop_following();
            return true;
        }
        let is_open = self.results.is_some() || self.chosen.is_some() || self.is_routing;
        if !is_open && self.note.is_empty() {
            return false;
        }
        if self.results.take().is_none() {
            self.chosen = None;
            self.is_routing = false;
            self.ends = vec![None, None];
            self.forget_routes();
        }
        self.clear_results();
        true
    }

    /// Back to the map, whatever there is
    fn leave(&mut self) {
        while self.back() {}
    }

    fn answer(&mut self, answer: web::Answer) {
        let Some((_, asked)) = self.asked.take_if(|(id, _)| *id == answer.id) else {
            return;
        };
        let broken = "The server sent an invalid response";
        let result = answer.result.and_then(|data| {
            match asked {
                Asked::Search(end) => {
                    let spots = web::read_places(&data).ok_or(broken)?;
                    self.asks_end = end;
                    self.found(spots);
                }
                Asked::What(place) => {
                    let spot = web::read_reverse(&data).unwrap_or_else(|| Spot::at(place));
                    // What was found can be a whole street, but someone wants to know about this.
                    let spot = Spot {
                        place,
                        area: None,
                        ..spot
                    };
                    self.note.clear();
                    self.show_side();
                    self.chosen = Some(spot);
                    self.draw();
                }
                Asked::Route => {
                    self.routes = web::read_routes(&data)?;
                    self.went.clone_from(&self.asks_about);
                    self.note.clear();
                    self.pick(0);
                }
            }
            Ok(())
        });
        if let Err(text) = result {
            self.note = text;
            self.draw();
        }
    }

    fn located(&mut self, found: Result<locate::Found, String>) {
        self.is_locating = false;
        match found {
            Ok(found) => {
                self.note.clear();
                self.here = Some(found);
                let zoom = self.mover.camera.zoom.max(CLOSE - 1.0);
                self.mover.look_at(Camera::at(found.place, zoom));
                if self.is_routing && self.ends[0].is_none() {
                    self.set_end(0, from_here(found.place));
                }
            }
            Err(text) => self.note = text,
        }
        self.draw();
    }

    fn favorite(&mut self) -> bool {
        let Some(spot) = self.chosen.clone() else {
            return false;
        };
        match self.saved.favorite(spot.place) {
            Some(i) => drop(self.saved.favorites.remove(i)),
            None => self.saved.favorites.push(spot),
        }
        self.store();
        self.draw();
        true
    }

    fn rename(&mut self, name: &str) {
        let name = name.trim();
        let Some(spot) = self.chosen.as_mut().filter(|_| !name.is_empty()) else {
            return;
        };
        name.clone_into(&mut spot.name);
        if let Some(i) = self.saved.favorite(spot.place) {
            name.clone_into(&mut self.saved.favorites[i].name);
            self.store();
        }
        self.draw();
    }

    fn store(&mut self) {
        let camera = self.mover.seen();
        self.saved.last = Some((camera.place(), camera.zoom));
        let Some(path) = &self.path else {
            return;
        };
        if let Err(e) = self.saved.store(path) {
            tracing::error!("can't write to {}: {e}", path.display());
            self.note = "Your places can’t be saved".into();
        }
    }

    fn copy(&mut self, text: String, seat: &str) {
        let mut props = vec![val("types", "text/plain;charset=utf-8,text/plain")];
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        self.copied = Some(text);
        self.out
            .batch(|em| em.upsert("clipboard", "copied", &props));
    }

    /// The place that is chosen, with a link that opens everywhere. Returns whether there is one.
    fn share(&self, seat: &str) -> bool {
        let is_some = self.chosen.is_some();
        self.chosen.iter().for_each(|s| self.share_spot(s, seat));
        is_some
    }

    fn share_spot(&self, spot: &Spot, seat: &str) {
        // Without an address, it is where it is.
        let detail = match spot.detail.is_empty() {
            true => spot.place.label(),
            false => spot.detail.clone(),
        };
        let text = match detail == spot.name {
            true => detail,
            false => format!("{}\n{detail}", spot.name),
        };
        let mut props = vec![
            val("parent", "w"),
            val("title", &*spot.name),
            val("text", text),
            val("url", spot.place.web_link(self.mover.camera.zoom)),
        ];
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        self.page(|page| page.put("share", "share", &props));
    }

    fn open_link(&mut self, url: &str) -> bool {
        let Some(opener) = self.opener.clone() else {
            return false;
        };
        self.requests += 1;
        let (seq, url) = (self.requests, [val("url", url)]);
        self.out.batch(|em| em.request("open", seq, &opener, &url));
        true
    }

    /// A `geo:` link that someone has opened, or something to search for
    fn open(&mut self, text: &str) {
        self.leave();
        self.show_side();
        match geo::read_link(text) {
            Some(Wanted::At(place, zoom)) => {
                self.chosen = Some(Spot::at(place));
                self.mover.look_at(Camera::at(place, zoom.unwrap_or(CLOSE)));
                self.draw();
            }
            Some(Wanted::Search(text)) => self.search_for(&text),
            None => self.search_for(text),
        }
    }

    /// It should be in the field, too, as if someone had typed it there.
    fn search_for(&mut self, text: &str) {
        self.typed = Some(text.trim().to_owned());
        self.draw();
        self.search(text, None);
    }

    // -- What people do ---------------------------------------------------------

    fn act(&mut self, name: &str, seat: &str) -> bool {
        let middle = self.mover.middle();
        let place = match &self.chosen {
            Some(spot) => spot.place,
            None => self.mover.seen().place(),
        };
        match name {
            "find" => {
                if self.is_routing {
                    self.leave();
                }
                self.show_side();
                self.draw();
                self.page(|page| page.focus("find", seat));
            }
            "side" if self.is_phone => {
                self.level = match self.level {
                    Level::Low => Level::Half,
                    _ => Level::Low,
                };
                self.draw();
            }
            "side" => {
                self.is_side_hidden = !self.is_side_hidden;
                self.draw();
            }
            "in" | "out" => {
                self.mover.zoom_step(name == "in", middle);
                self.draw_map();
            }
            "world" => {
                self.turn_to_north();
                let camera = self.mover.seen();
                self.mover.look_at(Camera {
                    y: 0.5,
                    zoom: 0.0,
                    ..camera
                });
                self.draw_map();
            }
            "tilt-more" => return self.turn((0.0, TILT)),
            "tilt-less" => return self.turn((0.0, -TILT)),
            "tilt" => return self.lean(),
            "turn-left" => return self.turn((-TURN, 0.0)),
            "turn-right" => return self.turn((TURN, 0.0)),
            "north" => {
                self.turn_to_north();
                self.draw_map();
            }
            "favorite" => return self.favorite(),
            "forget-recent" => {
                self.saved.recent.clear();
                self.store();
                self.draw();
            }
            "copy" => self.copy(place.label(), seat),
            "share" => return self.share(seat),
            "copy-link" => self.copy(place.link(self.mover.camera.zoom), seat),
            "directions" | "to" if !self.is_routing => {
                self.begin_route();
                self.find_route();
            }
            "swap" if self.is_routing && !self.is_following => {
                self.change_ends(|ends| ends.reverse());
            }
            "add-stop" => return self.add_stop(None),
            "route" => self.find_route(),
            "follow" => return self.follow(),
            "next" => return self.turn_page(true),
            "previous" => return self.turn_page(false),
            "again" => return self.again(),
            "back" => return self.back(),
            "settings" => self.settings.show(seat, &self.out),
            "close" => self.is_over = true,
            "here" if !self.is_locating => {
                self.is_locating = true;
                self.note = "Finding your location…".into();
                (self.locate)(locate::Wanted::Once);
                self.draw();
            }
            "what" | "from-point" | "to-point" | "via-point" | "copy-point" | "share-point" => {
                let Some(place) = self.point else {
                    return false;
                };
                match name {
                    "what" => self.wants(Wish::What(place)),
                    "from-point" | "to-point" | "via-point" if self.is_following => return false,
                    "from-point" => self.set_end(0, Spot::at(place)),
                    "to-point" => self.set_end(self.ends.len() - 1, Spot::at(place)),
                    "via-point" => return self.add_stop(Some(Spot::at(place))),
                    "share-point" => self.share_spot(&Spot::at(place), seat),
                    _ => self.copy(place.label(), seat),
                }
            }
            "toolbar" => {
                self.page(|page| page.message("customize", "bar-top", &[val("seat", seat)]))
            }
            "labels" => self.change("labels", &(!self.settings.is("labels")).to_string()),
            "buildings" => {
                self.change("buildings", &(!self.settings.is("buildings")).to_string());
            }
            "buildings-3d" => {
                let is_on = self.settings.is("buildings-3d");
                self.change("buildings-3d", &(!is_on).to_string());
            }
            _ => match name.split_once('-') {
                Some(("dark", value)) => self.change("dark-map", value),
                Some(("style", value)) => self.change("style", value),
                Some(("points", value)) => self.change("points", value),
                _ => return false,
            },
        }
        true
    }

    /// How far to the right, and how far to the horizon. Returns whether that is possible.
    fn turn(&mut self, by: (f64, f64)) -> bool {
        if self.mover.can_turn {
            self.mover.turn_by(by.0, by.1);
            self.draw_map();
        }
        self.mover.can_turn
    }

    /// To the side, or back to looking down. Returns whether that is possible.
    fn lean(&mut self) -> bool {
        if self.mover.can_turn {
            let goal = self.mover.goal();
            let pitch = if goal.pitch > 0.0 { 0.0 } else { LEAN };
            self.mover.turn_to(goal.bearing, pitch);
            self.draw_map();
        }
        self.mover.can_turn
    }

    /// As maps usually are
    fn turn_to_north(&mut self) {
        if !self.mover.goal().is_flat() {
            self.mover.turn_to(0.0, 0.0);
        }
    }

    /// Change a setting, as someone has chosen something in a menu.
    fn change(&mut self, key: &'static str, value: &str) {
        self.settings.set(key, value, &self.out);
        self.set(key, value);
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        if get(props, "key") == Some("Escape") {
            return self.back();
        }
        let mut items = draw::MENUS.iter().flat_map(|(_, items)| items.iter());
        let item = items.find(|(_, _, keys)| !keys.is_empty() && is_shortcut(keys, props));
        item.is_some_and(|(name, ..)| self.act(name, seat))
    }

    /// Keys without others, which only count if the map has the focus
    fn map_key(&mut self, props: &[Prop]) -> bool {
        if ["mod-ctrl", "mod-meta", "mod-alt"]
            .iter()
            .any(|m| has(props, m))
        {
            return false;
        }
        let middle = self.mover.middle();
        let key = get(props, "key").unwrap_or_default();
        if has(props, "mod-shift") && self.mover.can_turn {
            match key {
                "ArrowLeft" => return self.turn((-TURN, 0.0)),
                "ArrowRight" => return self.turn((TURN, 0.0)),
                "ArrowUp" => return self.turn((0.0, TILT)),
                "ArrowDown" => return self.turn((0.0, -TILT)),
                _ => {}
            }
        }
        if self.is_following {
            match key {
                "ArrowRight" | "ArrowDown" | "PageDown" | " " => return self.turn_page(true),
                "ArrowLeft" | "ArrowUp" | "PageUp" => return self.turn_page(false),
                _ => {}
            }
        }
        let by = match key {
            "ArrowLeft" => (STEP, 0.0),
            "ArrowRight" => (-STEP, 0.0),
            "ArrowUp" => (0.0, STEP),
            "ArrowDown" => (0.0, -STEP),
            key @ ("+" | "=" | "-") => {
                self.mover.zoom_step(key != "-", middle);
                self.draw_map();
                return true;
            }
            _ => return false,
        };
        self.mover.move_by(by);
        self.draw_map();
        true
    }

    fn pinch(&mut self, props: &[Prop], at: (f64, f64)) {
        let is_wheel = get(props, "source") == Some("wheel");
        self.pressed = None;
        match get(props, "phase").unwrap_or_default() {
            "double-tap" => self.mover.zoom_step(true, at),
            "move" if is_wheel => {
                // It goes in steps, so the map has to get there by itself.
                let by = number(props, "delta").unwrap_or(1.0).max(0.01).log2();
                self.mover.zoom_by(by, at);
            }
            _ if is_wheel => {}
            "start" => self.mover.pinch(at),
            "move" => {
                let scale = number(props, "scale").unwrap_or(1.0);
                let turned = number(props, "rotation").unwrap_or(0.0);
                self.mover.pinch_to(scale, turned, at);
            }
            _ => self.mover.end_pinch(at),
        }
        self.draw_map();
    }

    /// Whether that is between the buttons of the toolbar, where the window is dragged and not the map. In the full
    /// screen, there is nothing to drag.
    fn is_in_bar(&self, at: (f64, f64)) -> bool {
        at.1 < self.bar_height && !self.is_fullscreen
    }

    /// The pointer on the compass, which turns with it, and the map does, too. A click makes both as they usually are.
    /// Returns the same as for the map.
    fn hold_compass(&mut self, kind: &str, props: &[Prop], at: (f64, f64)) -> (bool, bool) {
        let middle = draw::COMPASS / 2.0;
        let from_middle = (at.0 - middle, at.1 - middle);
        match kind {
            "pointerdown" => {
                if !self.mover.can_turn || get(props, "button").unwrap_or("0") != "0" {
                    return (false, false);
                }
                self.mover.grab_to_turn(at);
                self.spin = Some(Spin::new(from_middle));
                return (true, true);
            }
            "pointermove" => {
                let Some(spin) = &mut self.spin else {
                    return (false, false);
                };
                if let Some(turned) = spin.turn(from_middle) {
                    self.mover.spin(turned);
                    self.draw_map();
                }
            }
            "pointerup" => {
                let Some(spin) = self.spin.take() else {
                    return (false, false);
                };
                if spin.is_click {
                    self.mover.stop();
                    self.turn_to_north();
                } else {
                    self.mover.end_spin();
                }
                self.draw_map();
            }
            "pointercancel" => {
                self.spin = None;
                self.mover.stop();
            }
            _ => {}
        }
        (true, false)
    }

    /// The pointer on the map. Returns whether it was handled, and whether it is needed until it is
    /// released.
    fn point_at(&mut self, kind: &str, props: &[Prop], at: (f64, f64)) -> (bool, bool) {
        let now = self.now();
        match kind {
            // The window gets it then.
            "pointerdown" if self.is_in_bar(at) => return (false, false),
            "pointerdown" => match get(props, "button").unwrap_or("0") {
                button @ ("0" | "2")
                    if self.mover.can_turn && (button == "2" || has(props, "mod-ctrl")) =>
                {
                    self.pressed = Some(at);
                    self.last_press = Some(at);
                    self.opens_popup = button == "2";
                    self.mover.grab_to_turn(at);
                    return (true, true);
                }
                "0" => {
                    self.pressed = Some(at);
                    self.last_press = Some(at);
                    self.mover.grab(at, now);
                    return (true, true);
                }
                "2" => self.open_popup(props, at),
                _ => return (false, false),
            },
            "pointermove" => {
                if !self.mover.is_held() {
                    return (false, false);
                }
                if let Some(from) = self.pressed
                    && (at.0 - from.0).hypot(at.1 - from.1) < STILL
                {
                    return (true, false);
                }
                self.pressed = None;
                // One of them holds it.
                self.mover.drag(at, now);
                self.mover.turn_with(at);
                self.draw_map();
            }
            "pointerup" => {
                if !self.mover.is_held() {
                    return (false, false);
                }
                let opens_popup = std::mem::take(&mut self.opens_popup);
                match self.pressed.take() {
                    Some(at) => {
                        self.mover.stop();
                        match opens_popup {
                            true => self.open_popup(props, at),
                            false => self.click(at),
                        }
                    }
                    None => {
                        self.mover.release(now);
                        self.draw_map();
                    }
                }
            }
            "pointercancel" => {
                self.pressed = None;
                self.opens_popup = false;
                self.mover.stop();
            }
            // Such as that it has got the pointer
            _ => {}
        }
        (true, false)
    }

    /// What can be done with this point
    fn open_popup(&mut self, props: &[Prop], at: (f64, f64)) {
        let (camera, size) = self.view();
        self.point = Some(camera.to_world(at, size).place());
        let can_add = self.can_add_stop();
        self.page(|page| draw::popup(props, can_add, page));
    }

    fn was_pressed_at(&self, at: (f64, f64)) -> bool {
        let far = |last: (f64, f64)| (last.0 - at.0).hypot(last.1 - at.1);
        self.last_press.is_some_and(|last| far(last) < 2.0 * STILL)
    }

    /// The pin there, if any
    fn click(&mut self, at: (f64, f64)) {
        let pins = self.pins_now();
        let far = |pin: &Pin| (pin.at.0 - at.0).hypot(pin.at.1 - at.1);
        let near = pins.iter().filter(|p| far(p) < NEAR);
        let Some(pin) = near.min_by(|a, b| far(a).total_cmp(&far(b))) else {
            return self.click_point(at);
        };
        let number = |start: &str| pin.id.strip_prefix(start)?.parse::<usize>().ok();
        let spot = match (number("found"), number("star")) {
            (Some(i), _) => self.results.as_ref().and_then(|r| r.get(i)),
            (_, Some(i)) => self.saved.favorites.get(i),
            _ => None,
        };
        let Some(spot) = spot.cloned() else {
            return;
        };
        if self.is_routing && self.asks_end.is_none() {
            // It isn't about a new place then.
            return;
        }
        self.choose(spot);
    }

    /// Such as a station or a museum
    fn click_point(&mut self, at: (f64, f64)) {
        let (camera, size) = self.view();
        let hit = self.labels.hit(at, &camera, size);
        let Some(hit) = hit.filter(|_| !self.is_routing || self.asks_end.is_some()) else {
            return;
        };
        self.choose(Spot {
            name: hit.text,
            detail: hit.what.to_owned(),
            ..Spot::at(hit.at.place())
        });
    }

    fn choose_row(&mut self, i: usize) {
        self.selected = Some(i);
        if let Some(spot) = self.spots().get(i).cloned() {
            return self.choose(spot);
        }
        self.go_to_step(i);
    }

    fn frame(&mut self, time: Option<f64>) {
        self.waits = false;
        // They are in microseconds.
        self.mover.frame(time.map(|t| t / 1e6));
        self.draw_map();
    }

    /// Returns whether it was handled, and whether the pointer is needed until it is released.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> (bool, bool) {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        let at = |name| number(props, name).unwrap_or(0.0);
        let point = (at("x"), at("y"));
        let entered = kind == "change" && has(props, "entered");
        if id.starts_with(consent::SHEET) {
            return (self.consent_event(kind, id, props), false);
        }
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window => return (true, false),
            Heard::Changed { key, .. } => {
                let value = self.settings.get(key).to_owned();
                self.set(key, &value);
                return (true, false);
            }
        }
        match (id, kind) {
            ("main", "action") if get(props, "name") == Some("settings") => {
                self.page(|page| page.message("activate", "w", &[]));
                return (self.act("settings", seat), false);
            }
            ("main", "open") => {
                self.page(|page| page.message("activate", "w", &[]));
                if let Some(url) = get(props, "url") {
                    self.open(url);
                }
            }
            ("main", "activate") => self.page(|page| page.message("activate", "w", &[])),
            ("main", "quit") | ("w", "close") => self.is_over = true,
            ("w", "configure") => {
                if device::configured("w", props) {
                    self.set_phone(device::is_phone("w"));
                    self.draw();
                }
                self.is_fullscreen = get(props, "mode") == Some("fullscreen");
                if let (Some(width), Some(height)) = (get(props, "width"), get(props, "height")) {
                    let size = [val("width", width), val("height", height)];
                    self.page(|page| page.patch("app-window", "w", &size));
                }
            }
            ("share", "done" | "close") => self.page(|page| page.remove("share", "share")),
            ("w", "activate") => self.page(|page| page.focus("map", seat)),
            ("body", "keydown") => return (self.key(props, seat), false),
            ("body", "resize") => {
                self.width = at("width");
                self.draw();
            }
            // Someone has closed the panel with the line at its side, or opened it again.
            ("split", "change") => {
                self.is_side_hidden = get(props, "collapsed") == Some("true");
                self.draw();
            }
            ("side-place", "resize") => {
                self.side_height = at("height");
                if at("width") > 0.0 {
                    self.side_width = at("width");
                }
                self.draw();
            }
            ("grip", _) => return self.pull_event(kind, props),
            ("bar-place", "resize") => {
                self.bar_height = at("height");
                self.draw();
            }
            ("map", "resize") => {
                self.mover.resize((at("width"), at("height")));
                let scale = number(props, "scale").unwrap_or(self.scale);
                if scale != self.scale && (0.25..=8.0).contains(&scale) {
                    self.scale = scale;
                    self.use_server();
                }
                self.draw_map();
            }
            ("map", "keydown") => return (self.map_key(props), false),
            ("map", "pinch") => self.pinch(props, point),
            ("map", "scroll") => {
                let by = (at("delta-x"), at("delta-y"));
                match self.wheel_zooms {
                    // One step is 20.
                    true => self.mover.zoom_by(by.1 / 40.0, point),
                    false => self.mover.move_by(by),
                }
                self.draw_map();
            }
            // The buttons in front of the map can be pressed twice, too.
            ("map", "dblclick") if self.is_in_bar(point) || !self.was_pressed_at(point) => {
                return (false, false);
            }
            ("map", "dblclick") => {
                self.mover.zoom_step(!has(props, "mod-shift"), point);
                self.draw_map();
            }
            ("map", _) => return self.point_at(kind, props, point),
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            ("find", "input" | "change") => {
                // It is still there after looking at a route.
                self.typed = Some(value.to_owned());
                if entered {
                    self.search(value, None);
                } else if value.is_empty() && self.results.is_some() {
                    self.clear_results();
                }
            }
            ("fav-name", "change") => self.rename(value),
            ("shelf", "change") => {
                self.shelf = match value {
                    "recent" => Shelf::Recent,
                    _ => Shelf::Favorites,
                };
                self.selected = None;
                self.draw();
            }
            ("alternative", "change") => {
                if let Ok(i) = value.parse() {
                    self.pick(i);
                }
            }
            ("mode", "change") => {
                self.mode = Mode::by_name(value).unwrap_or(self.mode);
                self.find_route();
            }
            ("list", "range") => {
                self.range = (at("first") as usize, at("last") as usize + 1);
                self.draw();
            }
            ("list", "select") => {
                if let Some(i) = get(props, "selected").and_then(|s| s.parse().ok()) {
                    self.choose_row(i);
                }
            }
            ("list", "open") => {}
            ("do-compass", _) => return self.hold_compass(kind, props, point),
            ("places", "reorder") => {
                let order = get(props, "order").unwrap_or_default();
                return (self.reorder_ends(order), false);
            }
            ("link-credit", "pointerdown") => return (self.open_link(COPYRIGHT), false),
            ("link-fix", "pointerdown") => return (self.open_link(FIX), false),
            _ => match (id.split_once('-'), kind) {
                (Some(("opt", key)), "change") => self.set(key, value),
                (Some(("stop", _)), _) => {
                    if let Some(i) = self.end_of(id)
                        && entered
                    {
                        match value.trim().is_empty() {
                            true => self.change_ends(|ends| ends[i] = None),
                            false => self.search(value, Some(i)),
                        }
                    }
                }
                (Some(("drop", _)), "press") => {
                    let end = self.end_of(id);
                    return (end.is_some_and(|i| self.drop_end(i)), false);
                }
                (Some(("do" | "side" | "menu" | "pop", name)), "press" | "activate") => {
                    return (self.act(name, seat), false);
                }
                _ => return (false, false),
            },
        }
        (true, false)
    }

    /// Returns whether to go on.
    fn update(&mut self, command: Command) -> bool {
        match command {
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let (is_handled, captures) = self.event(kind.as_str(), &id, &props);
                let mut answer = vec![val("handled", is_handled.to_string())];
                answer.extend(captures.then(|| val("capture", "true")));
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
                return !self.is_over;
            }
            Command::Response { kind, props, .. } if kind.as_str() == "frame" => {
                self.frame(number(&props, "time"));
            }
            Command::Response { kind, props, .. } if kind.as_str() == "buffer-formats" => {
                self.stage.begin(Formats::read(&props));
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } if kind.as_str() == "release" && target == stage::BUFFER => {
                if let Err(error) = self.stage.release(&props) {
                    self.stop_stage(&error);
                } else if has(&props, "error") {
                    self.draw_map();
                }
            }
            Command::Message { kind, props, .. } if kind.as_str() == "release" => {
                self.skyline.release(&props);
                // The flat ones may be needed again.
                if has(&props, "error") {
                    self.draw_map();
                }
            }
            Command::Request {
                kind, seq, props, ..
            } => {
                let answer = match &self.copied {
                    Some(text) if kind.as_str() == "paste" => {
                        let wanted = get(&props, "type").unwrap_or("*/*");
                        let own = ["text/plain;charset=utf-8", "text/plain"];
                        match byo::mime::choose(&own, wanted) {
                            Some(kind) => vec![val("type", kind), val("text", &**text)],
                            None => vec![val("error", "no-such-type")],
                        }
                    }
                    _ => vec![val("error", "unhandled")],
                };
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            // Someone else has copied something.
            Command::Destroy { kind, .. } if kind == "clipboard" => self.copied = None,
            Command::Upsert { kind, id, .. } if kind == "opener" => {
                self.opener = Some(id.to_string());
            }
            Command::Upsert { kind, props, .. } if kind == "theme" => {
                let accent = get(&props, "accent").filter(|_| has(&props, "current"));
                if let Some(accent) = accent.and_then(read_color) {
                    self.accent = accent;
                    self.draw_map();
                }
            }
            Command::Upsert { kind, props, .. } if kind == "appearance" => {
                self.is_dark = get(&props, "color-scheme") != Some("light");
                device::expect(device::says_phone(&props));
                self.set_phone(device::is_phone("w"));
                self.mover.has_motion = !has(&props, "reduced-motion");
                self.use_server();
                self.draw();
            }
            Command::Patch { kind, props, .. } if kind == "appearance" => {
                for prop in &props {
                    let is_removed = matches!(prop, Prop::Remove { .. });
                    match prop.key() {
                        "color-scheme" => {
                            self.is_dark = get(&props, "color-scheme") != Some("light");
                        }
                        "reduced-motion" => self.mover.has_motion = is_removed,
                        "device" => {
                            device::expect(device::says_phone(&props));
                            self.set_phone(device::is_phone("w"));
                        }
                        _ => {}
                    }
                }
                self.use_server();
                self.draw();
            }
            _ => {}
        }
        true
    }
}

/// `#rrggbb`
fn read_color(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#')?.get(..6)?;
    let [_, r, g, b] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
    Some([r, g, b])
}

fn from_here(place: Place) -> Spot {
    Spot {
        name: HERE.into(),
        ..Spot::at(place)
    }
}

/// Finds out where the computer is, on threads of their own. Each new wish to follow, or to stop that,
/// ends the one before.
fn locator(tell: Sender<Input>) -> impl Fn(locate::Wanted) {
    let turn = Arc::new(AtomicU64::new(0));
    move |wanted| {
        let tell = tell.clone();
        if wanted == locate::Wanted::Once {
            std::thread::spawn(move || {
                let found = |found: locate::Found| {
                    drop(tell.send(Input::Located(Ok(found))));
                    false
                };
                if let Err(e) = locate::find(found) {
                    drop(tell.send(Input::Located(Err(e))));
                }
            });
            return;
        }
        let own = turn.fetch_add(1, Ordering::Relaxed) + 1;
        if wanted == locate::Wanted::Stop {
            return;
        }
        let turn = turn.clone();
        std::thread::spawn(move || {
            let last = Cell::new(None);
            let moved = |found: locate::Found| {
                if turn.load(Ordering::Relaxed) != own {
                    return false;
                }
                last.replace(Some(found)) == Some(found)
                    || tell.send(Input::Moved(Ok(found))).is_ok()
            };
            if let Err(e) = locate::find(moved) {
                drop(tell.send(Input::Moved(Err(e))));
            }
        });
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let tell = sender.clone();
    let loader = Loader::new(Some(cache::folder()), move |news| {
        drop(tell.send(Input::News(news)));
    });
    let tell = sender.clone();
    let painters = Painters::new(painters::count(), move |painted| {
        drop(tell.send(Input::Painted(painted)));
    });
    let tell = sender.clone();
    let skyline = Skyline::new(move |picture| drop(tell.send(Input::Skyline(picture))));
    let tell = sender.clone();
    let renderer = std::env::var("BYO_MAPS_RENDERER").unwrap_or_default();
    let stage = Stage::new(Renderer::by_name(&renderer), move |news| {
        drop(tell.send(Input::Stage(news)));
    });
    let tell = sender.clone();
    let web = web::start(move |answer| drop(tell.send(Input::Answer(answer))));
    let locate = locator(sender.clone());
    let out = SharedOut::new(io::stdout());
    let mut maps = Maps::new(out, Some(saved::path()), loader, painters, web, locate);
    maps.skyline = skyline;
    maps.use_stage(stage);
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        drop(sender.send(Input::End));
    });
    let words: Vec<String> = std::env::args().skip(1).collect();
    if words == ["--settings"] {
        maps.act("settings", "");
    } else if !words.is_empty() {
        maps.open(&words.join(" "));
    }
    loop {
        let input = match maps.waits() {
            false => inputs.recv().map_err(RecvTimeoutError::from),
            true => inputs.recv_timeout(PATIENCE),
        };
        let input = match input {
            Ok(input) => input,
            Err(RecvTimeoutError::Timeout) => {
                maps.use_defaults();
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        };
        match input {
            Input::Commands(commands) => {
                if !commands.into_iter().all(|c| maps.update(c)) {
                    break;
                }
            }
            Input::News(news) => maps.learn(news),
            Input::Painted(painted) => maps.learn_painted(painted),
            Input::Skyline(picture) => maps.learn_skyline(picture),
            Input::Stage(news) => maps.learn_stage(news),
            Input::Answer(answer) => maps.answer(answer),
            Input::Located(found) => maps.located(found),
            Input::Moved(found) => maps.moved(found),
            Input::End => break,
        }
    }
    maps.store();
}

#[cfg(test)]
mod tests;

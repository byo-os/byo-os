//! Maps of OpenStreetMap. See MAPS.md for what is sent to whom.

mod cache;
mod canvas;
mod draw;
mod geo;
mod line;
mod loader;
mod locate;
mod motion;
mod saved;
mod settings;
mod tiles;
mod web;

use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::Prop;
use byo::protocol::Command;
use byo_kit::icons::Picture;
use byo_kit::keys::is_shortcut;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, has, number};
use byo_kit::settings::{Heard, Settings};

use canvas::Canvas;
use draw::{Look, Pin, Row};
use geo::{Area, Camera, Place, Wanted};
use loader::{Loader, News, Server};
use motion::Mover;
use saved::Saved;
use web::{Mode, Question, Route, Spot};

const APP: &str = "org.byo.Maps";
const DOMAIN: &str = "maps";
const COPYRIGHT: &str = "https://www.openstreetmap.org/copyright";
const FIX: &str = "https://www.openstreetmap.org/fixthemap";

/// Who is asked for what, unless someone has set something else
const SETTINGS: [(&str, &str); 5] = [
    ("tiles", "https://tile.openstreetmap.org/{z}/{x}/{y}.png"),
    ("tiles-credit", "© OpenStreetMap contributors"),
    ("tiles-max-zoom", "19"),
    ("search", "https://nominatim.openstreetmap.org"),
    (
        "routes",
        "https://routing.openstreetmap.de/routed-{mode}/route/v1/driving",
    ),
];

/// How close to look at a place that has no size
const CLOSE: f64 = 16.0;
/// How far the pointer may move for a click, in pixels
const STILL: f64 = 4.0;
/// How far from a pin counts
const NEAR: f64 = 16.0;
/// How many favorites the map shows at once
const PINS: usize = 60;
const STEP: f64 = 80.0;
const HERE: &str = "Where I am";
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
    Answer(web::Answer),
    Located(Result<locate::Found, String>),
    End,
}

struct Maps {
    out: SharedOut,
    path: Option<PathBuf>,
    loader: Loader,
    web: Sender<Question>,
    /// Finds out where the computer is, if someone asks.
    locate: Box<dyn Fn()>,
    language: String,
    began: Instant,

    mover: Mover,
    canvas: Canvas,
    generation: u64,
    /// Whether it was asked when the next frame is
    waits: bool,
    requests: u64,
    /// Where the pointer was pressed, if it hasn't moved since
    pressed: Option<(f64, f64)>,
    /// What the menu is about
    point: Option<Place>,

    saved: Saved,
    shelf: Shelf,
    results: Option<Vec<Spot>>,
    /// The end of a route that the results are for
    asks_end: Option<usize>,
    chosen: Option<Spot>,
    is_routing: bool,
    ends: [Option<Spot>; 2],
    mode: Mode,
    route: Option<Route>,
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

    /// Whether the settings have said where to get tiles. Until then, nobody is asked, as it could be the
    /// wrong one.
    knows_server: bool,
    server: String,
    credit: String,
    search_server: String,
    route_server: String,
    /// `auto`, `always` or `never`
    dark: String,
    is_dark: bool,
    wheel_zooms: bool,
    is_imperial: bool,

    width: f64,
    selected: Option<usize>,
    range: (usize, usize),
    /// What the list and the views around the map were told last
    list: Option<(usize, Option<usize>)>,
    look: Option<(String, &'static str, &'static str)>,
    settings: Settings,
    bar: Parts,
    top: Parts,
    items: Parts,
    titles: Parts,
    pins: Parts,
    over: Parts,
}

impl Maps {
    fn new(
        out: SharedOut,
        path: Option<PathBuf>,
        loader: Loader,
        web: Sender<Question>,
        locate: impl Fn() + 'static,
    ) -> Self {
        let saved = path.as_deref().map(Saved::load).unwrap_or_default();
        let default = |key: &str| {
            let found = SETTINGS.iter().find(|(k, _)| *k == key);
            found
                .map(|(_, value)| (*value).to_owned())
                .unwrap_or_default()
        };
        out.batch(|em| {
            em.observe_many(&["appearance", "opener"])?;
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
        let settings = Settings::new(DOMAIN, APP, &settings::CARDS);
        settings.start(&out);
        let mut maps = Self {
            out,
            path,
            loader,
            web,
            locate: Box::new(locate),
            language: web::language(),
            began: Instant::now(),
            mover: Mover::new(saved::start(&saved)),
            canvas: Canvas::default(),
            generation: 0,
            waits: false,
            requests: 0,
            pressed: None,
            point: None,
            saved,
            shelf: Shelf::Favorites,
            results: None,
            asks_end: None,
            chosen: None,
            is_routing: false,
            ends: [None, None],
            mode: Mode::default(),
            route: None,
            asked: None,
            note: String::new(),
            trouble: String::new(),
            here: None,
            is_locating: false,
            copied: None,
            opener: None,
            is_over: false,
            knows_server: false,
            server: default("tiles"),
            credit: default("tiles-credit"),
            search_server: default("search"),
            route_server: default("routes"),
            dark: settings.get("dark-map").to_owned(),
            is_dark: true,
            wheel_zooms: false,
            is_imperial: false,
            width: 0.0,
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
        };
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
        match self.route.as_ref().filter(|_| is_shown) {
            Some(route) => &route.steps,
            None => &[],
        }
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
                false => geo::distance(step.length, self.is_imperial),
            },
        });
        spots.chain(steps).collect()
    }

    // -- Drawing ----------------------------------------------------------------

    fn draw(&mut self) {
        let mut page = Page::new(());
        draw::all(self, &mut page);
        page.send(&self.out);
        self.draw_map();
    }

    fn pins_now(&self) -> Vec<Pin> {
        let (camera, size) = (self.mover.camera, self.mover.size);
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
            for (end, name) in self.ends.iter().zip(["A", "B"]) {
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
        self.canvas.draw(&self.mover.camera, size, most, &mut page);
        let pins = draw::pins(&self.pins_now());
        self.pins.update("pins", pins, &mut page);
        let over = draw::over(self);
        self.over.update("over", over, &mut page);
        page.send(&self.out);
        for (tile, image) in self.canvas.forget() {
            self.loader.forget(tile);
            if let Some(image) = image {
                self.out.lock().forget(image);
            }
        }
        let goal = self.mover.goal();
        let wanted = tiles::visible(&goal, size, tiles::level(goal.zoom, most));
        let wanted = wanted.into_iter().map(tiles::Tile::wrapped);
        if self.knows_server {
            self.loader.want(wanted.collect());
        }
        if self.mover.goes_on() && !self.waits {
            self.waits = true;
            self.requests += 1;
            let (seq, none) = (self.requests, [] as [Prop; 0]);
            self.out.batch(|em| em.request("frame", seq, "map", &none));
        }
    }

    /// Get the pictures from where the settings say.
    fn use_server(&mut self) {
        if !self.knows_server {
            return;
        }
        let is_dark = match self.dark.as_str() {
            "always" => true,
            "never" => false,
            _ => self.is_dark,
        };
        let generation = self.loader.use_server(Server {
            url: self.server.clone(),
            is_dark,
        });
        if generation != self.generation {
            self.generation = generation;
            let images = self.canvas.clear();
            self.draw_map();
            for image in images {
                self.out.lock().forget(image);
            }
        }
    }

    fn learn(&mut self, news: News) {
        match news {
            News::Tile {
                tile,
                generation,
                picture,
            } => {
                if generation == self.generation {
                    self.learn_tile(tile, picture);
                }
            }
            News::Trouble(text) => {
                text.clone_into(&mut self.trouble);
                self.draw();
            }
        }
    }

    fn learn_tile(&mut self, tile: tiles::Tile, picture: Option<Picture>) {
        let image = picture.map(|p| self.out.lock().upload(&p));
        let old = self.canvas.put(tile, image);
        self.draw_map();
        if let Some(old) = old {
            self.out.lock().forget(old);
        }
    }

    fn set(&mut self, key: &str, value: &str) {
        match key {
            "tiles" => {
                self.knows_server = true;
                value.clone_into(&mut self.server);
            }
            "tiles-credit" => value.clone_into(&mut self.credit),
            "tiles-max-zoom" => {
                let most = value.parse::<f64>().ok().filter(|z| z.is_finite());
                let highest = f64::from(canvas::LEVELS - 1);
                self.mover.most = most.unwrap_or(19.0).round().clamp(1.0, highest);
                self.mover.resize(self.mover.size);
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
            self.set(key, value);
        }
    }

    // -- Places -----------------------------------------------------------------

    fn ask(&mut self, asked: Asked, url: String, note: &str) {
        self.requests += 1;
        let id = self.requests;
        self.asked = Some((id, asked));
        note.clone_into(&mut self.note);
        if self.web.send(Question { id, url }).is_err() {
            self.asked = None;
            self.note = "Nobody can be asked.".into();
        }
        self.draw();
    }

    fn view_area(&self) -> Option<Area> {
        let size = self.mover.size;
        let corner = |at| self.mover.camera.to_world(at, size).place();
        let area = Area {
            from: corner((0.0, size.1)),
            to: corner((size.0, 0.0)),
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
        self.chosen = None;
        self.asks_end = end;
        let known = match geo::read_link(text) {
            Some(Wanted::Search(text)) => return self.search(&text, end),
            Some(Wanted::At(place, _)) => Some(place),
            None => geo::read_place(text),
        };
        if let Some(place) = known {
            // Nobody has to be asked for that.
            self.asked = None;
            return self.found(vec![Spot::at(place)]);
        }
        let area = self.view_area();
        let url = web::search_url(&self.search_server, text, area, &self.language);
        self.ask(Asked::Search(end), url, "Searching…");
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
            self.note = "Nothing was found.".into();
            return self.draw();
        }
        let places: Vec<Place> = spots.iter().map(|s| s.place).collect();
        self.results = Some(spots);
        if let Some(area) = Area::around(&places) {
            self.show(area);
        }
        self.draw();
    }

    fn show(&mut self, area: Area) {
        let camera = Camera::showing(area, self.mover.size, CLOSE + 1.0);
        self.mover.go(camera);
    }

    fn show_spot(&mut self, spot: &Spot) {
        match spot.area {
            Some(area) => self.show(area),
            None => {
                let zoom = self.mover.camera.zoom.max(CLOSE);
                self.mover.go(Camera::at(spot.place, zoom));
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
            self.ends[end] = Some(spot);
            return self.find_route();
        }
        self.show_spot(&spot);
        self.chosen = Some(spot);
        // The others are still on the map, but not in the list.
        self.results = None;
        self.selected = None;
        self.note.clear();
        self.draw();
    }

    fn find_route(&mut self) {
        self.route = None;
        self.canvas.set_line(Vec::new());
        let [Some(from), Some(to)] = &self.ends else {
            self.note.clear();
            return self.draw();
        };
        let url = web::route_url(&self.route_server, self.mode, from.place, to.place);
        self.ask(Asked::Route, url, "Finding the way…");
    }

    /// With what is known about it already
    fn begin_route(&mut self) {
        if self.is_routing {
            return;
        }
        self.is_routing = true;
        self.results = None;
        self.asks_end = None;
        self.asked = None;
        self.selected = None;
        let here = self.here.map(|h| Spot {
            name: HERE.into(),
            ..Spot::at(h.place)
        });
        self.ends = [here, self.chosen.take()];
    }

    fn set_end(&mut self, end: usize, spot: Spot) {
        self.begin_route();
        self.asks_end = None;
        self.results = None;
        self.ends[end] = Some(spot);
        self.find_route();
    }

    /// Back to where one was before. Returns whether there was something.
    fn back(&mut self) -> bool {
        let is_open = self.results.is_some() || self.chosen.is_some() || self.is_routing;
        if !is_open && self.note.is_empty() {
            return false;
        }
        if self.results.take().is_none() {
            self.chosen = None;
            self.is_routing = false;
            self.route = None;
            self.ends = [None, None];
            self.canvas.set_line(Vec::new());
        }
        self.clear_results();
        true
    }

    fn answer(&mut self, answer: web::Answer) {
        let Some((_, asked)) = self.asked.take_if(|(id, _)| *id == answer.id) else {
            return;
        };
        let broken = "The answer makes no sense.";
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
                    self.chosen = Some(spot);
                    self.draw();
                }
                Asked::Route => {
                    let route = web::read_route(&data)?;
                    let line = route.line.iter().map(|p| p.point()).collect();
                    self.canvas.set_line(line);
                    if let Some(area) = Area::around(&route.line) {
                        self.show(area);
                    }
                    self.route = Some(route);
                    self.note.clear();
                    self.draw();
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
                self.mover.go(Camera::at(found.place, zoom));
                if self.is_routing && self.ends[0].is_none() {
                    let spot = Spot::at(found.place);
                    let name = HERE.into();
                    self.set_end(0, Spot { name, ..spot });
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
        let camera = self.mover.goal();
        self.saved.last = Some((camera.place(), camera.zoom));
        let Some(path) = &self.path else {
            return;
        };
        if let Err(e) = self.saved.store(path) {
            tracing::error!("can't write to {}: {e}", path.display());
            self.note = "Your places can’t be saved.".into();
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
        let Some(spot) = &self.chosen else {
            return false;
        };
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
        true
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
        self.back();
        match geo::read_link(text) {
            Some(Wanted::At(place, zoom)) => {
                self.chosen = Some(Spot::at(place));
                self.mover.go(Camera::at(place, zoom.unwrap_or(CLOSE)));
                self.draw();
            }
            Some(Wanted::Search(text)) => self.search(&text, None),
            None => self.search(text, None),
        }
    }

    // -- What people do ---------------------------------------------------------

    fn act(&mut self, name: &str, seat: &str) -> bool {
        let size = self.mover.size;
        let middle = (size.0 / 2.0, size.1 / 2.0);
        let place = match &self.chosen {
            Some(spot) => spot.place,
            None => self.mover.camera.place(),
        };
        match name {
            "find" => {
                if self.is_routing {
                    self.back();
                }
                self.page(|page| page.focus("find", seat));
            }
            "in" | "out" => {
                self.mover.zoom_step(name == "in", middle);
                self.draw_map();
            }
            "world" => {
                let camera = self.mover.camera;
                self.mover.go(Camera {
                    y: 0.5,
                    zoom: 0.0,
                    ..camera
                });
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
            "swap" if self.is_routing => {
                self.ends.swap(0, 1);
                self.find_route();
            }
            "back" => return self.back(),
            "settings" => self.settings.show("w", seat, &self.out),
            "close" => self.is_over = true,
            "here" if !self.is_locating => {
                self.is_locating = true;
                self.note = "Finding out where you are…".into();
                (self.locate)();
                self.draw();
            }
            "what" | "from-point" | "to-point" | "copy-point" => {
                let Some(place) = self.point else {
                    return false;
                };
                match name {
                    "what" => {
                        self.back();
                        let server = &self.search_server;
                        let url = web::reverse_url(server, place, &self.language);
                        self.ask(Asked::What(place), url, "Searching…");
                    }
                    "from-point" => self.set_end(0, Spot::at(place)),
                    "to-point" => self.set_end(1, Spot::at(place)),
                    _ => self.copy(place.label(), seat),
                }
            }
            "toolbar" => {
                self.page(|page| page.message("customize", "bar-top", &[val("seat", seat)]))
            }
            _ => {
                let Some(dark) = name.strip_prefix("dark-") else {
                    return false;
                };
                self.settings.set("dark-map", dark, &self.out);
                self.set("dark-map", dark);
            }
        }
        true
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
        let size = self.mover.size;
        let middle = (size.0 / 2.0, size.1 / 2.0);
        let by = match get(props, "key").unwrap_or_default() {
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
                self.mover.pinch_to(scale, at);
            }
            _ => self.mover.end_pinch(at),
        }
        self.draw_map();
    }

    /// The pointer on the map. Returns whether it was handled, and whether it is needed until it is
    /// released.
    fn point_at(&mut self, kind: &str, props: &[Prop], at: (f64, f64)) -> (bool, bool) {
        let now = self.now();
        match kind {
            "pointerdown" => match get(props, "button").unwrap_or("0") {
                "0" => {
                    self.pressed = Some(at);
                    self.mover.grab(at, now);
                    return (true, true);
                }
                "2" => {
                    let point = self.mover.camera.to_world(at, self.mover.size);
                    self.point = Some(point.place());
                    self.page(|page| draw::popup(props, page));
                }
                _ => return (false, false),
            },
            "pointermove" => {
                if !self.mover.is_dragged() {
                    return (false, false);
                }
                if let Some(from) = self.pressed
                    && (at.0 - from.0).hypot(at.1 - from.1) < STILL
                {
                    return (true, false);
                }
                self.pressed = None;
                self.mover.drag(at, now);
                self.draw_map();
            }
            "pointerup" => {
                if !self.mover.is_dragged() {
                    return (false, false);
                }
                match self.pressed.take() {
                    Some(at) => {
                        self.mover.stop();
                        self.click(at);
                    }
                    None => {
                        self.mover.release(now);
                        self.draw_map();
                    }
                }
            }
            _ => {
                self.pressed = None;
                self.mover.stop();
            }
        }
        (true, false)
    }

    /// The pin there, if any
    fn click(&mut self, at: (f64, f64)) {
        let pins = self.pins_now();
        let far = |pin: &Pin| (pin.at.0 - at.0).hypot(pin.at.1 - at.1);
        let near = pins.iter().filter(|p| far(p) < NEAR);
        let Some(pin) = near.min_by(|a, b| far(a).total_cmp(&far(b))) else {
            return;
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

    fn choose_row(&mut self, i: usize) {
        self.selected = Some(i);
        if let Some(spot) = self.spots().get(i).cloned() {
            return self.choose(spot);
        }
        if let Some(place) = self.steps().get(i).map(|s| s.place) {
            let zoom = self.mover.camera.zoom.max(CLOSE);
            self.mover.go(Camera::at(place, zoom));
        }
        self.draw();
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
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Sheet => return (true, false),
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
            ("map", "resize") => {
                self.mover.resize((at("width"), at("height")));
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
            ("map", "dblclick") => {
                self.mover.zoom_step(!has(props, "mod-shift"), point);
                self.draw_map();
            }
            ("map", _) => return self.point_at(kind, props, point),
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            ("find", "change") if entered => self.search(value, None),
            ("find", "input") if value.is_empty() && self.results.is_some() => {
                self.clear_results();
            }
            ("from", "change") if entered => self.search(value, Some(0)),
            ("to", "change") if entered => self.search(value, Some(1)),
            ("find" | "from" | "to", _) => {}
            ("fav-name", "change") => self.rename(value),
            ("shelf", "change") => {
                self.shelf = match value {
                    "recent" => Shelf::Recent,
                    _ => Shelf::Favorites,
                };
                self.selected = None;
                self.draw();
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
            ("link-credit", "pointerdown") => return (self.open_link(COPYRIGHT), false),
            ("link-fix", "pointerdown") => return (self.open_link(FIX), false),
            _ => match (id.split_once('-'), kind) {
                (Some(("opt", key)), "change") => self.set(key, value),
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
            Command::Upsert { kind, props, .. } if kind == "appearance" => {
                self.is_dark = get(&props, "color-scheme") != Some("light");
                self.mover.has_motion = !has(&props, "reduced-motion");
                self.use_server();
            }
            Command::Patch { kind, props, .. } if kind == "appearance" => {
                for prop in &props {
                    let is_removed = matches!(prop, Prop::Remove { .. });
                    match prop.key() {
                        "color-scheme" => {
                            self.is_dark = get(&props, "color-scheme") != Some("light");
                        }
                        "reduced-motion" => self.mover.has_motion = is_removed,
                        _ => {}
                    }
                }
                self.use_server();
            }
            _ => {}
        }
        true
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
    let web = web::start(move |answer| drop(tell.send(Input::Answer(answer))));
    let tell = sender.clone();
    let locate = move || {
        let tell = tell.clone();
        std::thread::spawn(move || drop(tell.send(Input::Located(locate::find()))));
    };
    let out = SharedOut::new(io::stdout());
    let mut maps = Maps::new(out, Some(saved::path()), loader, web, locate);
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
        let input = match maps.knows_server {
            true => inputs.recv().map_err(RecvTimeoutError::from),
            false => inputs.recv_timeout(PATIENCE),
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
            Input::Answer(answer) => maps.answer(answer),
            Input::Located(found) => maps.located(found),
            Input::End => break,
        }
    }
    maps.store();
}

#[cfg(test)]
mod tests;

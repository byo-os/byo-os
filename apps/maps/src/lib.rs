//! Maps of OpenStreetMap. See MAPS.md for what is sent to whom.

mod asking;
mod draw;
mod follow;
mod following;
mod panel;
mod places;
mod scene;
mod settings;
mod web;

use std::cell::Cell;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::Prop;
use byo::pipes::Io;
use byo::protocol::Command;
use byo_kit::device;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, has, number};
use byo_kit::settings::{Heard, Settings};
use byo_kit::{tr, tr_later, tr_now};

use byo_kit::consent as question;
use byo_map::chrome::COMPASS;
use byo_map::consent::{Consent, Service};
use byo_map::gpu::Devices;
use byo_map::hands::{self, Did, Hands};
use byo_map::ids::Ids;
use byo_map::loader::{Loader, News};
use byo_map::map::{Change, Map, Requests};
use byo_map::painters::{Painted, Painters};
use byo_map::saved::Saved;
use byo_map::search::{self, Question, Spot};
use byo_map::skyline::Skyline;
use byo_map::sources::{COPYRIGHT, DOMAIN, Sources};
use byo_map::stage::{Renderer, Stage};
use byo_map::style::Theme;
use byo_map::{cache, consent, geo, locate, painters, saved, skyline, sources, stage};
use draw::{Look, Pin, Row};
use follow::{Position, Way};
use geo::{Camera, Place};
use panel::{Level, Pull};
use web::{Mode, Route};

const APP: &str = "org.byo.Maps";
const FIX: &str = "https://www.openstreetmap.org/fixthemap";

/// Who is asked for directions, unless someone has set something else. Everything else is in [`sources::SETTINGS`].
const ROUTES: (&str, &str) = (
    "routes",
    "https://routing.openstreetmap.de/routed-{mode}/route/v1/driving",
);

/// The settings without which nobody knows where to get the map
const SOURCES: [&str; 3] = ["style", "vector-tiles", "tiles"];
/// How close to look at a place that has no size
const CLOSE: f64 = 16.0;
/// How far from a pin counts
const NEAR: f64 = 16.0;
/// How many favorites the map shows at once
const PINS: usize = 60;
const HERE: &str = tr_later!("Current Location");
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
    Answer(search::Answer),
    Located(Result<locate::Found, String>),
    /// The same while someone follows directions
    Moved(Result<locate::Found, String>),
    End,
}

struct Maps {
    out: SharedOut,
    path: Option<PathBuf>,
    web: Sender<Question>,
    /// Finds out where the computer is, if someone asks.
    locate: Box<dyn Fn(locate::Wanted)>,
    language: String,
    began: Instant,

    map: Map,
    hands: Hands,
    /// The color that people have chosen for everything
    accent: Option<[u8; 3]>,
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
    here: Option<locate::Found>,
    is_locating: bool,
    copied: Option<String>,
    opener: Option<String>,
    /// Nothing is left to do.
    is_over: bool,

    /// The settings that nothing was heard about yet. Before that, nobody knows whom to ask, and
    /// whether that is allowed.
    waits_for: Vec<&'static str>,
    sources: Sources,
    route_server: String,
    is_dark: bool,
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
    doing: byo_kit::activity::Activity,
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
        byo_kit::formats::observe(&out);
        out.batch(|em| {
            em.observe_many(&["appearance", "opener", "theme"])?;
            for (key, value) in defaults() {
                let props = [
                    val("domain", DOMAIN),
                    val("key", key),
                    val("default", value),
                ];
                em.upsert("setting", &format!("opt-{key}"), &props)?;
            }
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let settings = Settings::new(
            byo_kit::here!(),
            DOMAIN,
            APP,
            byo_kit::tr_later!("Maps"),
            &settings::CARDS,
        );
        settings.start(&out);
        let services = [Service::Search, Service::Routes].map(Service::key);
        let waits_for = defaults().map(|(key, _)| key).chain(services);
        let waits_for = waits_for.chain(["style"]);
        let waits_for = waits_for.collect();
        let map = Map::new(
            out.clone(),
            "map",
            &Ids::default(),
            loader,
            painters,
            Requests::default(),
            saved::start(&saved),
        );
        let mut maps = Self {
            out,
            path,
            web,
            locate: Box::new(locate),
            language: search::language(),
            began: Instant::now(),
            map,
            hands: Hands::default(),
            accent: None,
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
            here: None,
            is_locating: false,
            copied: None,
            opener: None,
            is_over: false,
            waits_for,
            sources: Sources::default(),
            route_server: ROUTES.1.to_owned(),
            is_dark: true,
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
            doing: Default::default(),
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
        maps.page(|page| draw::window(&maps.map, page));
        maps.draw();
        maps
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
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
                false => {
                    // Translators: How far to go until the next step of the directions
                    let distance = geo::distance(step.length, self.is_imperial);
                    tr!("Then {distance}", distance)
                }
            },
        });
        spots.chain(steps).collect()
    }

    // -- Drawing ----------------------------------------------------------------

    /// How much of the map is covered at the top, right, bottom and left
    fn cover(&self) -> [f64; 4] {
        let bottom = match !self.is_side_hidden && self.is_narrow() {
            // After the window got narrow, it takes a moment until this is known.
            true => self.resting_height().min(self.map.mover.size.1 * 0.75),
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
        match self.settings.get("dark-map") {
            "always" => true,
            "never" => false,
            _ => self.is_dark,
        }
    }

    fn theme(&self) -> Theme {
        Theme::new(self.is_map_dark(), self.settings.get("style") == "quiet")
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
        self.map.mover.cover(self.cover());
        let mut page = Page::new(());
        draw::all(self, &mut page);
        page.send(&self.out);
        self.draw_map();
    }

    fn pins_now(&self) -> Vec<Pin> {
        let (camera, size) = self.map.view();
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

    // -- What people do ---------------------------------------------------------

    fn act(&mut self, name: &str, seat: &str) -> bool {
        let middle = self.map.mover.middle();
        let place = match &self.chosen {
            Some(spot) => spot.place,
            None => self.map.mover.seen().place(),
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
                self.map.mover.zoom_step(name == "in", middle);
                self.draw_map();
            }
            "world" => {
                hands::to_north(&mut self.map.mover);
                let camera = self.map.mover.seen();
                self.map.mover.look_at(Camera {
                    y: 0.5,
                    zoom: 0.0,
                    ..camera
                });
                self.draw_map();
            }
            "tilt-more" => return self.turn((0.0, hands::TILT)),
            "tilt-less" => return self.turn((0.0, -hands::TILT)),
            "tilt" => return self.lean(),
            "turn-left" => return self.turn((-hands::TURN, 0.0)),
            "turn-right" => return self.turn((hands::TURN, 0.0)),
            "north" => {
                hands::to_north(&mut self.map.mover);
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
            "copy-link" => self.copy(place.link(self.map.mover.camera.zoom), seat),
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
                self.note = tr!("Finding your location…").into();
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
        let did = self.hands.turn(&mut self.map.mover, by);
        self.did(did, &[]).0
    }

    /// To the side, or back to looking down. Returns whether that is possible.
    fn lean(&mut self) -> bool {
        let can_turn = hands::lean(&mut self.map.mover);
        if can_turn {
            self.draw_map();
        }
        can_turn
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
        let item = byo_kit::menus::pressed(&draw::MENUS, props);
        item.is_some_and(|name| self.act(name, seat))
    }

    /// Keys for the steps of a route, which only count if the map has the focus
    fn step_key(&mut self, props: &[Prop]) -> bool {
        let others = ["mod-ctrl", "mod-meta", "mod-alt", "mod-shift"];
        if !self.is_following || others.iter().any(|m| has(props, m)) {
            return false;
        }
        match get(props, "key").unwrap_or_default() {
            "ArrowRight" | "ArrowDown" | "PageDown" | " " => self.turn_page(true),
            "ArrowLeft" | "ArrowUp" | "PageUp" => self.turn_page(false),
            _ => false,
        }
    }

    /// Whether that is between the buttons of the toolbar, where the window is dragged and not the map. In the full
    /// screen, there is nothing to drag.
    fn is_in_bar(&self, at: (f64, f64)) -> bool {
        at.1 < self.bar_height && !self.is_fullscreen
    }

    /// Something on the map. Returns the same as for other events.
    fn map_event(&mut self, kind: &str, props: &[Prop]) -> (bool, bool) {
        let at = hands::point(props);
        // The window gets it then.
        if matches!(kind, "pointerdown" | "dblclick") && self.is_in_bar(at) {
            return (false, false);
        }
        if kind == "keydown" && self.step_key(props) {
            return (true, false);
        }
        let now = self.now();
        let did = self.hands.event(&mut self.map.mover, kind, props, now);
        self.did(did, props)
    }

    fn did(&mut self, did: Did, props: &[Prop]) -> (bool, bool) {
        match did {
            Did::Nothing => return (false, false),
            Did::Handled => {}
            Did::Held => return (true, true),
            Did::Moved => self.draw_map(),
            Did::Clicked(at) => self.click(at),
            Did::Menu(at) => self.open_popup(props, at),
        }
        (true, false)
    }

    /// What can be done with this point
    fn open_popup(&mut self, props: &[Prop], at: (f64, f64)) {
        let (camera, size) = self.map.view();
        self.point = Some(camera.to_world(at, size).place());
        let can_add = self.can_add_stop();
        self.page(|page| draw::popup(props, can_add, page));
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
        let (camera, size) = self.map.view();
        let hit = self.map.labels.hit(at, &camera, size);
        let Some(hit) = hit.filter(|_| !self.is_routing || self.asks_end.is_some()) else {
            return;
        };
        self.choose(Spot {
            name: hit.text,
            detail: tr_now!(hit.what).to_owned(),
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

    /// Returns whether it was handled, and whether the pointer is needed until it is released.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> (bool, bool) {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        let at = |name| number(props, name).unwrap_or(0.0);
        let entered = kind == "change" && has(props, "entered");
        if id.starts_with(question::SHEET) {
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
                self.page(|page| page.resize("w", props));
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
                let size = (at("width"), at("height"));
                self.map.resize(size, number(props, "scale"));
                self.draw_map();
            }
            ("map", _) => return self.map_event(kind, props),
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
            ("do-compass", _) => {
                let mover = &mut self.map.mover;
                let did = self.hands.hold_compass(mover, kind, props, COMPASS);
                return self.did(did, props);
            }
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
            Command::Response {
                kind, seq, props, ..
            } if kind.as_str() == "frame" => {
                if self.map.learn_frame(seq, number(&props, "time")) {
                    self.draw_map();
                }
            }
            Command::Response {
                kind, seq, props, ..
            } if kind.as_str() == "buffer-formats" => {
                self.map.learn_formats(seq, &props);
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } if kind.as_str() == "release" => {
                let change = self.map.release(&target, &props);
                self.changed(change.unwrap_or(Change::Nothing));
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
                    self.accent = Some(accent);
                    self.use_options();
                }
            }
            Command::Upsert { kind, props, .. } if kind == "appearance" => {
                self.is_dark = get(&props, "color-scheme") != Some("light");
                device::expect(device::says_phone(&props));
                self.set_phone(device::is_phone("w"));
                self.map.mover.has_motion = !has(&props, "reduced-motion");
                self.use_options();
                self.draw();
            }
            Command::Patch { kind, props, .. } if kind == "appearance" => {
                for prop in &props {
                    let is_removed = matches!(prop, Prop::Remove { .. });
                    match prop.key() {
                        "color-scheme" => {
                            self.is_dark = get(&props, "color-scheme") != Some("light");
                        }
                        "reduced-motion" => self.map.mover.has_motion = is_removed,
                        "device" => {
                            device::expect(device::says_phone(&props));
                            self.set_phone(device::is_phone("w"));
                        }
                        _ => {}
                    }
                }
                self.use_options();
                self.draw();
            }
            _ => {}
        }
        true
    }
}

/// The settings that aren't on a card, with what they are if nobody has said anything
fn defaults() -> impl Iterator<Item = (&'static str, &'static str)> {
    sources::SETTINGS.into_iter().chain([ROUTES])
}

/// `#rrggbb`
fn read_color(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#')?.get(..6)?;
    let [_, r, g, b] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
    Some([r, g, b])
}

fn from_here(place: Place) -> Spot {
    Spot {
        name: tr_now!(HERE).into(),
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

/// Until its window is closed
pub fn run(io: Io, args: Vec<String>) -> i32 {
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
    let skyline = Skyline::new(Ids::default(), move |picture| {
        drop(tell.send(Input::Skyline(picture)))
    });
    let tell = sender.clone();
    let renderer = std::env::var("BYO_MAPS_RENDERER").unwrap_or_default();
    let stage = Stage::new(
        Ids::default(),
        Renderer::by_name(&renderer),
        &Devices::default(),
        move |news| {
            drop(tell.send(Input::Stage(news)));
        },
    );
    let tell = sender.clone();
    let web = search::start(move |answer| drop(tell.send(Input::Answer(answer))));
    let locate = locator(sender.clone());
    let out = SharedOut::new(io.output);
    let mut maps = Maps::new(out, Some(saved::path()), loader, painters, web, locate);
    maps.map.skyline = skyline;
    maps.map.use_stage(stage);
    std::thread::spawn(move || {
        byo_kit::input::read_from(io.input, |commands| {
            drop(sender.send(Input::Commands(commands)))
        });
        drop(sender.send(Input::End));
    });
    let words = args;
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
                if byo_kit::formats::is_new(&commands) {
                    maps.language = search::language();
                    maps.page(|page| page.patch("app-window", "w", &[val("title", tr!("Maps"))]));
                    maps.draw();
                }
                if !commands.into_iter().all(|c| maps.update(c)) {
                    break;
                }
            }
            Input::News(news) => maps.learn(news),
            Input::Painted(painted) => {
                let change = maps.map.learn_painted(painted);
                maps.changed(change);
            }
            Input::Skyline(picture) => {
                let change = maps.map.learn_skyline(picture);
                maps.changed(change);
            }
            Input::Stage(news) => maps.learn_stage(news),
            Input::Answer(answer) => maps.answer(answer),
            Input::Located(found) => maps.located(found),
            Input::Moved(found) => maps.moved(found),
            Input::End => break,
        }
    }
    maps.store();
    0
}

#[cfg(test)]
mod tests;

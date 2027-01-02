//! One map in the window of an app, with its buttons, and without what the app puts on it.

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts};
use byo_kit::props::{get, has, number};
use byo_kit::tr;
use byo_map::chrome::{self, COMPASS};
use byo_map::drawings::Drawing;
use byo_map::geo::{Area, Camera, Place};
use byo_map::hands::{self, Allowed, Did, Hands};
use byo_map::ids::Ids;
use byo_map::locate::Found;
use byo_map::map::{Map, Options};
use byo_map::sources::Sources;
use byo_map::style::{Points, Theme};

use crate::colors::Palette;

/// How close to look at a place that has no size
pub const CLOSE: f64 = 16.0;
/// How close one pin is shown if the app says nothing
const ALONE: f64 = 14.0;

type At = (f64, f64);

/// What all maps have in common: what people have set in Maps, and what the desktop looks like
#[derive(Debug, Clone, PartialEq)]
pub struct Common {
    /// Nobody is asked before it is known where the map is from.
    pub sources: Option<Sources>,
    pub languages: Vec<String>,
    pub palette: Palette,
    pub has_motion: bool,
    pub wheel_zooms: bool,
    pub is_imperial: bool,
}

/// What an app has said about what can be seen. Each of them only counts if it changes.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Given {
    place: Option<Place>,
    zoom: Option<f64>,
    heading: Option<f64>,
    tilt: Option<f64>,
}

impl Given {
    fn read(props: &[Prop], start: &str) -> Self {
        let of = |name: &str| {
            let found = number(props, &format!("{start}{name}"));
            found.filter(|n| n.is_finite())
        };
        let place = of("latitude").zip(of("longitude"));
        Self {
            place: place.and_then(|(lat, lon)| Place::new(lat, lon)),
            zoom: of("zoom"),
            heading: of("heading"),
            tilt: of("tilt"),
        }
    }

    fn or(self, other: Self) -> Self {
        Self {
            place: self.place.or(other.place),
            zoom: self.zoom.or(other.zoom),
            heading: self.heading.or(other.heading),
            tilt: self.tilt.or(other.tilt),
        }
    }

    /// What is new in this one
    fn since(self, old: Self) -> Self {
        fn new<T: PartialEq>(now: Option<T>, old: Option<T>) -> Option<T> {
            if now == old { None } else { now }
        }
        Self {
            place: new(self.place, old.place),
            zoom: new(self.zoom, old.zoom),
            heading: new(self.heading, old.heading),
            tilt: new(self.tilt, old.tilt),
        }
    }

    fn is_empty(self) -> bool {
        self == Self::default()
    }

    fn camera(self, now: Camera) -> Camera {
        let at = self.place.map(|p| p.point());
        let camera = Camera {
            x: at.map_or(now.x, |p| p.x),
            y: at.map_or(now.y, |p| p.y),
            zoom: self.zoom.unwrap_or(now.zoom).clamp(0.0, 22.0),
            bearing: self.heading.unwrap_or(now.bearing),
            pitch: self.tilt.unwrap_or(now.pitch).clamp(0.0, 60.0),
        };
        camera.upright()
    }
}

pub struct View {
    ids: Ids,
    pub map: Map,
    hands: Hands,
    props: Vec<Prop>,
    given: Given,
    /// Nobody has said what should be seen, so it is all that is on the map.
    shows_all: bool,
    /// It has changed since it was drawn.
    is_new: bool,
    /// What the app was told about the camera last
    told: Option<Camera>,
    /// Where the computer is, if someone wants to see that
    pub here: Option<Found>,
    pub is_locating: bool,
    has_focus: bool,
    over: Parts,
    dot: Parts,
}

/// What an event on the map means for whoever has it
#[derive(Debug, PartialEq)]
pub enum Heard {
    Nothing,
    Handled,
    Held,
    /// Someone has clicked there.
    Clicked(At),
    Menu(At),
    /// Someone wants to see where the computer is.
    Locate,
    Credit,
}

/// Whether something is allowed, which it is without the prop
fn allows(props: &[Prop], name: &str) -> bool {
    !matches!(get(props, name), Some("false" | "off" | "no"))
}

impl View {
    pub fn new(ids: Ids, map: Map) -> Self {
        Self {
            ids,
            map,
            hands: Hands::default(),
            props: Vec::new(),
            given: Given::default(),
            shows_all: true,
            is_new: true,
            told: None,
            here: None,
            is_locating: false,
            has_focus: false,
            over: Parts::default(),
            dot: Parts::default(),
        }
    }

    pub fn props(&self) -> &[Prop] {
        &self.props
    }

    pub fn shows_all(&self) -> bool {
        self.shows_all
    }

    pub fn id(&self, part: &str) -> String {
        self.ids.of(part)
    }

    /// What the app says, and what is the same for all
    pub fn learn(&mut self, props: &[Prop], common: &Common) {
        let is_first = self.props.is_empty() && self.given.is_empty();
        self.props = props.to_vec();
        self.map.mover.has_motion = common.has_motion;
        self.hands.wheel_zooms = common.wheel_zooms;
        self.hands.allowed = Allowed {
            scroll: allows(props, "can-scroll"),
            zoom: allows(props, "can-zoom"),
            rotate: allows(props, "can-rotate"),
            tilt: allows(props, "can-tilt"),
        };
        let given = Given::read(props, "");
        let wanted = match is_first {
            true => given.or(Given::read(props, "default-")),
            false => given.since(self.given),
        };
        self.given = given;
        if !wanted.is_empty() {
            let now = match is_first {
                true => Camera {
                    zoom: if wanted.place.is_some() { ALONE } else { 0.0 },
                    ..self.map.mover.seen()
                },
                false => self.map.mover.seen(),
            };
            self.look(wanted.camera(now));
            // Only how close it is says nothing about where.
            self.shows_all = is_first && wanted.place.is_none();
        }
        let options = self.options(common);
        let change = self.map.use_options(options);
        self.is_new |= change != byo_map::map::Change::Nothing;
        self.is_new = true;
    }

    fn look(&mut self, camera: Camera) {
        match self.map.mover.size.0 < 1.0 {
            // Nobody has seen it yet.
            true => {
                let has_motion = std::mem::replace(&mut self.map.mover.has_motion, false);
                self.map.mover.look_from(camera);
                self.map.mover.has_motion = has_motion;
            }
            false => self.map.mover.look_from(camera),
        }
    }

    fn options(&self, common: &Common) -> Options {
        let of = |name| get(&self.props, name).unwrap_or_default();
        let is_dark = self.is_dark(common);
        let palette = Palette {
            is_dark,
            ..common.palette
        };
        let colors = of("colors").split_whitespace().filter_map(|pair| {
            let (name, color) = pair.split_once('=')?;
            Some((name, palette.read(color)?))
        });
        let theme = Theme::new(is_dark, of("look") == "quiet")
            .painted(colors)
            .without(of("hide").split_whitespace());
        let buildings = get(&self.props, "buildings").unwrap_or("flat");
        Options {
            is_classic: of("look") == "classic",
            theme,
            has_names: allows(&self.props, "labels"),
            points: Points::by_name(get(&self.props, "points").unwrap_or("few")),
            has_houses: !matches!(buildings, "none" | "false"),
            has_walls: buildings == "3d",
            accent: common.palette.accent,
            sources: common.sources.clone(),
            languages: common.languages.clone(),
        }
    }

    pub fn is_dark(&self, common: &Common) -> bool {
        match get(&self.props, "scheme") {
            Some("dark") => true,
            Some("light") => false,
            _ => common.palette.is_dark,
        }
    }

    fn has_control(&self, name: &str) -> bool {
        let controls = get(&self.props, "controls").unwrap_or_default();
        controls.split_whitespace().any(|c| c == name)
    }

    /// Whether anyone can do something with it
    fn is_used(&self) -> bool {
        let Allowed {
            scroll,
            zoom,
            rotate,
            tilt,
        } = self.hands.allowed;
        scroll || zoom || (rotate || tilt) && self.map.mover.can_turn
    }

    // -- what it looks like -----------------------------------------------------------------------

    pub fn root(&self) -> Vec<Prop> {
        let Allowed {
            scroll,
            zoom,
            rotate,
            ..
        } = self.hands.allowed;
        let class = get(&self.props, "class").unwrap_or_default();
        let ring = match self.has_focus {
            true => "skin-focus-ring",
            false => "",
        };
        let label = get(&self.props, "aria-label").or(get(&self.props, "label"));
        let mut events =
            "resize,pointerdown,pointermove,pointerup,pointercancel,keydown,focus,blur".to_owned();
        for (is_wanted, name) in [
            (zoom || rotate, "pinch"),
            (scroll || zoom && self.hands.wheel_zooms, "scroll"),
            (zoom, "dblclick"),
        ] {
            if is_wanted {
                events.push(',');
                events.push_str(name);
            }
        }
        let mut props = vec![
            // Left is the west in every language.
            val(
                "class",
                format!("relative dir-ltr overflow-clip bg-control/30 {class} {ring}"),
            ),
            // Tiles would stick out at round corners.
            val("clip-corners", "true"),
            val("events", events),
            val("role", "application"),
            val("aria-label", label.unwrap_or(tr!("Map"))),
        ];
        if self.is_used() {
            props.push(val("focusable", "controls"));
        }
        if scroll {
            // Fingers move the map, and not what is around it.
            props.push(val("touch-action", "none"));
        }
        props
    }

    /// All that is in the root, with everything that is shown now. `marks` is in front of the map and behind the buttons.
    pub fn window(&mut self, common: &Common, page: &mut Page, marks: impl FnOnce(&mut Page)) {
        let class = "absolute left-0 top-0 w-0 h-0";
        self.map.window(page);
        let (dot, over) = (self.dot(), self.over(common));
        whole(&mut self.dot, &self.ids.of("dot"), class, dot, page);
        page.view(&self.ids.of("marks"), class, marks);
        // Otherwise, nobody could press what is below it.
        let class = "absolute left-0 top-0 w-full h-full dir-auto pointer-events-none";
        whole(&mut self.over, &self.ids.of("over"), class, over, page);
    }

    /// The next frame may look different, so have us told when that is. Nothing is drawn or loaded before that, and as the
    /// compositor doesn't answer for what can't be seen, nothing is at all then.
    pub fn refresh(&mut self) {
        self.is_new = true;
        if self.map.mover.size.0 >= 1.0 {
            self.map.ask_frame();
        }
    }

    /// Draw it. `places` are all that are on it. Returns whether what is on it has to be drawn in the same page, if there is
    /// something that it could be on.
    pub fn draw(&mut self, common: &Common, places: &[Place], page: &mut Page) -> bool {
        self.is_new = false;
        if self.shows_all
            && let Some(area) = Area::around(places)
        {
            // It is there from the beginning.
            let has_motion = std::mem::replace(&mut self.map.mover.has_motion, false);
            self.map.mover.show(area, ALONE);
            self.map.mover.has_motion = has_motion;
        }
        let is_shown = self.map.draw(page);
        if is_shown {
            self.front(common, page);
        }
        is_shown
    }

    /// The buttons and the dot, for the camera of what is shown
    pub fn front(&mut self, common: &Common, page: &mut Page) {
        let dot = self.dot();
        self.dot.update(&self.ids.of("dot"), dot, page);
        let over = self.over(common);
        self.over.update(&self.ids.of("over"), over, page);
    }

    /// Where a place is in the window now
    pub fn at(&self, place: Place) -> At {
        let (camera, size) = self.map.view();
        camera.to_screen_near(place.point(), size)
    }

    pub fn size(&self) -> At {
        self.map.view().1
    }

    /// What is at a place of the window
    pub fn place(&self, at: At) -> Place {
        let (camera, size) = self.map.view();
        camera.to_world(at, size).place()
    }

    /// Where the computer is, and how exact that is
    fn dot(&self) -> Vec<Part> {
        let Some(here) = self.here else {
            return Vec::new();
        };
        let (camera, size) = self.map.view();
        let at = self.at(here.place);
        let radius = here.accuracy / camera.meters();
        // If that is all of the window, it doesn't help.
        let is_fine = radius <= size.0.max(size.1);
        let side = 2.0 * if is_fine { radius.max(8.0) } else { 8.0 };
        let props = [
            val(
                "class",
                "absolute flex-row items-center justify-center rounded-full bg-accent/20 pointer-events-none",
            ),
            val("left", format!("{:.1}", at.0 - side / 2.0)),
            val("top", format!("{:.1}", at.1 - side / 2.0)),
            val("width", format!("{side:.1}")),
            val("height", format!("{side:.1}")),
            val("aria-label", tr!("Current Location")),
        ];
        let inner = self.ids.of("here-dot");
        vec![Part::new("view", self.ids.of("here"), |id, page| {
            page.put_with("view", id, &props, |page| {
                let class = "w-4 h-4 shrink-0 rounded-full bg-accent border-2 border-white";
                page.view(&inner, class, |_| ());
            });
        })]
    }

    fn over(&self, common: &Common) -> Vec<Part> {
        let (camera, size) = self.map.view();
        let ids = &self.ids;
        let mut side = Vec::new();
        if self.map.mover.can_turn {
            if self.has_control("compass") {
                side.push(chrome::compass(ids, camera.bearing, &[]));
            }
            if self.has_control("tilt") {
                let pitch = self.map.mover.goal().pitch;
                side.push(chrome::tilt(ids, pitch, &[]));
            }
        }
        let button = |name, icon, label| {
            let what = vec![val("icon", icon), val("aria-label", label)];
            chrome::button(ids, name, what, &[])
        };
        if self.has_control("zoom") {
            side.push(button("in", "sf:plus fd:list-add", tr!("Zoom In")));
            side.push(button("out", "sf:minus fd:list-remove", tr!("Zoom Out")));
        }
        if self.has_control("locate") {
            let icon = match self.here {
                Some(_) => "sf:location.fill fd:mark-location",
                None => "sf:location fd:mark-location",
            };
            let mut what = vec![
                val("icon", icon),
                val("aria-label", tr!("Current Location")),
            ];
            what.extend(self.is_locating.then(|| flag("disabled")));
            side.push(chrome::button(ids, "locate", what, &[]));
        }
        let mut all = Vec::new();
        if !side.is_empty() {
            all.push(Part::new("view", ids.of("side"), |id, page| {
                let class =
                    "absolute top-safe-or-2 end-safe-or-2 flex-col gap-2 pointer-events-auto";
                page.view(id, class, |page| {
                    side.into_iter().for_each(|part| part.draw(page));
                });
            }));
        }
        let scale = self.has_control("scale") && size.0 >= 240.0;
        let scale = scale.then(|| chrome::scale(ids, camera.meters(), common.is_imperial));
        let credit = chrome::credit(ids, &self.map.credit(), true);
        all.push(Part::new("view", ids.of("bottom"), |id, page| {
            let class =
                "absolute bottom-safe-or-1 left-safe-or-1 right-safe-or-1 flex-row items-end gap-1";
            page.view(id, class, |page| {
                if let Some(scale) = scale {
                    scale.draw(page);
                }
                page.view(&ids.of("between"), "flex-1 min-w-0", |_| ());
                page.view(
                    &ids.of("by"),
                    "min-w-0 flex-row pointer-events-auto",
                    |page| {
                        credit.draw(page);
                    },
                );
            });
        }));
        all
    }

    // -- what people do ---------------------------------------------------------------------------

    /// An event of the root, or of one of the buttons. `now` is in seconds.
    pub fn event(&mut self, part: &str, kind: &str, props: &[Prop], now: f64) -> Heard {
        let mover = &mut self.map.mover;
        let did = match (part, kind) {
            ("root", "resize") => {
                let side = |name| number(props, name).unwrap_or(0.0);
                let size = (side("width"), side("height"));
                self.map.resize(size, number(props, "scale"));
                self.refresh();
                return Heard::Handled;
            }
            ("root", "focus" | "blur") => {
                self.has_focus = kind == "focus" && !has(props, "directional");
                return Heard::Handled;
            }
            ("root", _) => self.hands.event(mover, kind, props, now),
            ("do-compass", _) => self.hands.hold_compass(mover, kind, props, COMPASS),
            ("do-tilt", "press") if hands::lean(mover) => Did::Moved,
            ("do-in" | "do-out", "press") => {
                let middle = mover.middle();
                mover.zoom_step(part == "do-in", middle);
                Did::Moved
            }
            ("do-locate", "press") => return Heard::Locate,
            ("link-credit", "pointerdown") => return Heard::Credit,
            _ => return Heard::Nothing,
        };
        match did {
            Did::Nothing => Heard::Nothing,
            Did::Handled => Heard::Handled,
            Did::Held => Heard::Held,
            Did::Moved => {
                self.shows_all = false;
                self.refresh();
                Heard::Handled
            }
            Did::Clicked(at) => Heard::Clicked(at),
            Did::Menu(at) => Heard::Menu(at),
        }
    }

    /// Show a place, as close as it is, or as the app says.
    pub fn show_place(&mut self, place: Place, props: &[Prop]) {
        let given = Given {
            place: Some(place),
            ..Given::read(props, "")
        };
        self.go(given.camera(self.map.mover.seen()));
    }

    /// Show a place from close up.
    pub fn come_close(&mut self, place: Place) {
        let now = self.map.mover.seen();
        let zoom = Some(now.zoom.max(CLOSE));
        let given = Given {
            place: Some(place),
            zoom,
            ..Given::default()
        };
        self.go(given.camera(now));
    }

    fn go(&mut self, camera: Camera) {
        self.shows_all = false;
        self.look(camera);
        self.refresh();
    }

    /// Show all of some places.
    pub fn fit(&mut self, places: &[Place], around: f64) {
        // The same way around the world for all of them
        let Some(area) = Area::around(places) else {
            return;
        };
        self.shows_all = false;
        self.map.mover.show_with(area, CLOSE, around);
        self.refresh();
    }

    pub fn set_drawings(&mut self, all: Vec<Drawing>) {
        if self.map.set_drawings(all) {
            self.refresh();
        }
    }

    /// What the app should hear about the camera, once it rests somewhere else
    pub fn rested(&mut self) -> Option<Vec<Prop>> {
        let mover = &self.map.mover;
        if mover.goes_on() || mover.is_held() || mover.size.0 < 1.0 {
            return None;
        }
        let now = mover.seen().upright();
        let is_first = self.told.is_none();
        if self.told.is_some_and(|old| is_same(old, now)) {
            return None;
        }
        self.told = Some(now);
        if is_first && !self.given.is_empty() {
            // That is what it has said.
            return None;
        }
        let mut props = vec![
            val("zoom", format!("{:.3}", now.zoom)),
            val("heading", format!("{:.1}", 0.0 + now.bearing)),
            val("tilt", format!("{:.1}", now.pitch)),
        ];
        // What is around the computer would say where that is.
        let is_private = self
            .here
            .is_some_and(|here| mover.shows(here.place.point()));
        match is_private {
            true => props.push(flag("private")),
            false => props.extend(crate::marks::said(now.place())),
        }
        Some(props)
    }

    /// The name of a station or so, which the map has there
    pub fn name_at(&self, at: At) -> Option<(String, Place)> {
        let (camera, size) = self.map.view();
        let hit = self.map.labels.hit(at, &camera, size)?;
        Some((hit.text, hit.at.place()))
    }
}

fn is_same(a: Camera, b: Camera) -> bool {
    let far = ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt() * b.scale();
    far < 0.5
        && (a.zoom - b.zoom).abs() < 1e-3
        && (a.bearing - b.bearing).abs() < 0.05
        && (a.pitch - b.pitch).abs() < 0.05
}

/// A view with parts, all of which are sent and remembered
fn whole(known: &mut Parts, id: &str, class: &str, parts: Vec<Part>, page: &mut Page) {
    known.clear();
    known.update(id, parts.clone(), &mut Page::new(()));
    page.view(id, class, |page| {
        parts.into_iter().for_each(|part| part.draw(page));
    });
}

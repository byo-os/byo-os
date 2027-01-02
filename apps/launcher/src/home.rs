//! The home screen of a phone, instead of the dock: pages with the icons of all apps, and up to four of them in a dock below.
//! It is always behind the windows. See `HOME.md`.
//!
//! All fingers go to one view, and what they are on is found by where it is, as the same finger can press an app, move it,
//! go to the next page or search. A mouse is a finger here, too, and so are two fingers on a touchpad, but for pressing.

mod draw;
pub mod pages;

use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::localized::is_mirrored;
use byo_kit::mirror;
use byo_kit::motion::{Point, SOFT, STARTS, Track, is_far, lands, rubber};
use byo_kit::out::val;
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_kit::scrolls::{Scroll, Wheel};
use byo_kit::{tr, tr_now};

use crate::place::Area;
use crate::{Does, Launcher, apart, is, local, text};
use pages::{ICON, IN_DOCK, IN_FOLDER, Layout, Pages, Tile, is_in};

/// Behind windows, in front of the wallpaper, and as minimized windows are elsewhere
const ORDER: &str = "-800";

/// Our objects for the settings, and their keys in the domain `home`
const PAGES: &str = "set-home-pages";
const DOCK: &str = "set-home-dock";

/// The view that gets all that fingers do, and the name of the folder that is open
pub const VIEW: &str = "home";
const NAME: &str = "home-folder-name";

/// What the status bar takes until someone says it
const STATUS: f64 = 44.0;

/// How long something is held until that is about the thing itself
const HOLD: Duration = Duration::from_millis(500);
/// How far one has to pull down to search, and how far everything goes along
const SEARCHES: f64 = 70.0;
const PULLS: f64 = 90.0;
/// How far one can pull where there is no other page
const BEYOND: f64 = 120.0;
/// A page that is this far from its place still moves, so whoever presses it wants to stop it.
const MOVES: f64 = 12.0;

/// How close to the edge of the screen an app has to be held to get to the next page, and for how long
const EDGE: f64 = 18.0;
const TURNS: Duration = Duration::from_millis(650);
/// How close the middles of two icons have to be to make a folder of them, and for how long
const NEAR: f64 = 24.0;
const JOINS: Duration = Duration::from_millis(300);
/// How long an app has to be somewhere until the others make space
const YIELDS: Duration = Duration::from_millis(180);
/// How long it takes to get to its place, in milliseconds
const LANDS: u32 = 200;

/// These only make sense where there are several windows next to each other.
const DESKTOP_ONLY: [&str; 2] = ["byo-all-windows", "byo-show-desktop"];

/// What can be done with a folder, which is known by its first app
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FolderDoes {
    Open,
    Rename,
    Ungroup,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Way {
    /// It isn't clear yet.
    Open,
    Sideways,
    Down,
    /// It was held, and there is a menu now.
    Held,
    /// Something that does nothing here
    Nowhere,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Row {
    Page,
    Dock,
    Folder,
}

/// Something that a finger can be on
#[derive(Debug, Clone, PartialEq)]
struct Spot {
    tile: Tile,
    row: Row,
    /// Its picture on the screen
    icon: Area,
}

/// A finger on the home screen. There is only one at a time, whoever it is.
struct Press {
    seat: Option<String>,
    from: Point,
    at: Point,
    track: Track,
    way: Way,
    on: Option<Spot>,
    holds_at: Option<Instant>,
    /// How far the pages were from their place when it came
    shift: f64,
    /// Fingers on a touchpad, which scroll, but press nothing
    is_touchpad: bool,
}

/// Pages that go on by themselves: how far they were from their place then, and how fast
#[derive(Debug, Clone, Copy)]
struct Slide {
    since: Instant,
    offset: f64,
    speed: f64,
}

/// Where something goes
#[derive(Debug, Clone, PartialEq)]
enum Target {
    Page(usize, usize),
    Dock(usize),
    /// Into the folder that begins with this app, or into a new one with it
    Join(String),
}

/// What someone moves to another place
struct Carried {
    tile: Tile,
    /// Where the finger is in its icon
    inside: Point,
    /// Everything without it
    pages: Pages,
    dock: Vec<String>,
    /// The place that others leave free for it. It is never one of `Join`.
    place: Target,
    joins: Option<String>,
    /// Where it was held last, and when that counts
    aim: Option<(Target, Instant)>,
    /// It is at the left or right edge, and when that turns the page
    edge: Option<(isize, Instant)>,
}

/// It was let go, and is on the way to its place.
struct Landing {
    tile: Tile,
    /// It isn't in its place yet, but there is space for it. Not if it goes into a folder.
    is_hidden: bool,
    at: Area,
    until: Instant,
}

#[derive(Default)]
pub struct Home {
    /// This is a phone.
    pub(crate) is_on: bool,
    is_drawn: bool,
    /// What people have made of it, or nothing if they haven't yet
    chosen: Option<Pages>,
    /// How many of the apps that are kept in the dock are in this one, if not as many as fit
    dock_size: Option<usize>,
    page: usize,
    press: Option<Press>,
    wheel: Wheel,
    slide: Option<Slide>,
    carried: Option<Carried>,
    landing: Option<Landing>,
    /// The first app of the folder that is open
    folder: Option<String>,
    /// Its name gets the focus once it is there.
    is_naming: bool,
    drawn: draw::Drawn,
}

fn middle([x, y, width, height]: Area) -> Point {
    Point {
        x: x + width / 2.0,
        y: y + height / 2.0,
    }
}

fn way(x: f64, y: f64) -> Way {
    match (x.abs(), y) {
        (side, down) if side.max(down.abs()) < STARTS => Way::Open,
        (side, down) if side > down.abs() => Way::Sideways,
        (_, down) if down > 0.0 => Way::Down,
        // What goes up from the edge is for the window daemon.
        _ => Way::Nowhere,
    }
}

impl Home {
    pub fn settings() -> [(&'static str, &'static str); 2] {
        [(PAGES, "pages"), (DOCK, "dock-size")]
    }

    /// Go on with what there was in another part.
    pub fn begin(&mut self, old: &Self) {
        self.is_on = true;
        self.page = old.page;
        self.chosen.clone_from(&old.chosen);
        self.dock_size = old.dock_size;
    }

    /// How far the pages are from their place, if nobody touches them
    fn offset(&self, now: Instant) -> f64 {
        self.slide.map_or(0.0, |s| {
            SOFT.after(s.offset, s.speed, now.saturating_duration_since(s.since))
        })
    }

    /// How far they are from the place of the page while a finger moves them. There may be nothing at that side.
    fn dragged(&self, count: usize) -> f64 {
        let Some(press) = self.press.as_ref().filter(|p| p.way == Way::Sideways) else {
            return 0.0;
        };
        let x = press.shift + press.at.x - press.from.x;
        let is_end = x > 0.0 && self.page == 0 || x < 0.0 && self.page + 1 >= count;
        if is_end { rubber(x, BEYOND) } else { x }
    }

    fn pulled(&self) -> f64 {
        let press = self.press.as_ref().filter(|p| p.way == Way::Down);
        press.map_or(0.0, |p| rubber((p.at.y - p.from.y).max(0.0), PULLS))
    }

    fn is_dragged(&self) -> bool {
        let press = self.press.as_ref();
        press.is_some_and(|p| matches!(p.way, Way::Sideways | Way::Down))
    }

    pub fn next(&self) -> Option<Instant> {
        let carried = self.carried.as_ref();
        let times = [
            self.press.as_ref().and_then(|p| p.holds_at),
            carried.and_then(|c| c.aim.as_ref()).map(|(_, at)| *at),
            carried.and_then(|c| c.edge).map(|(_, at)| at),
            self.landing.as_ref().map(|l| l.until),
        ];
        times.into_iter().flatten().min()
    }
}

impl Launcher {
    /// It may have become a phone, or isn't one any more.
    pub fn follow_device(&mut self) {
        self.role = apart::Role::new(&self.tree, self.own.as_deref());
        let is_phone = self.role.is_phone;
        if self.home.is_on == is_phone {
            return;
        }
        self.open(false, None);
        self.close_stack();
        let mut page = Page::new(());
        match is_phone {
            true => self.leave_dock(&mut page),
            false => {
                self.leave_home(&mut page);
                crate::draw::frame(&mut page);
            }
        }
        page.send(&self.out);
        self.home.is_on = is_phone;
        self.reserve();
    }

    /// There is no such phone any more.
    pub fn end_home(&mut self) {
        self.open(false, None);
        if self.menu.take().is_some() {
            self.out.batch(|em| em.destroy("popup", "menu"));
        }
        let mut page = Page::new(());
        self.leave_home(&mut page);
        page.send(&self.out);
    }

    fn leave_home(&mut self, page: &mut Page) {
        if self.home.is_drawn {
            page.remove("view", VIEW);
        }
        self.home.drawn.leave(page);
        let old = std::mem::take(&mut self.home);
        // What people have chosen is still so.
        (self.home.chosen, self.home.dock_size) = (old.chosen, old.dock_size);
        // The home screen of the phone may only have got another part.
        self.home.page = old.page;
        self.place.on.forget(page);
    }

    /// Where a pointer is on the screen, from where lines begin: in Arabic and Hebrew, the first icon and the first page are at the
    /// right, and everything here is measured from there.
    fn point(&self, props: &[Prop]) -> Point {
        let (left, top) = self.place.on.corner;
        let side = |name, start: f64| number(props, name).unwrap_or(start) - start;
        let (x, y) = (side("client-x", left), side("client-y", top));
        let x = if is_mirrored() { self.width - x } else { x };
        Point { x, y }
    }

    /// Where something of that is on the screen
    fn seen_at_home(&self, [x, y, width, height]: Area) -> Area {
        let x = if is_mirrored() {
            self.width - x - width
        } else {
            x
        };
        [x, y, width, height]
    }

    fn layout(&self) -> Layout {
        let reserved = self.reserved("top");
        let top = if reserved > 0.0 { reserved } else { STATUS };
        if self.width > self.height {
            let mut sides = [self.reserved("left"), top, self.reserved("right")];
            if is_mirrored() {
                sides.swap(0, 2);
            }
            return Layout::wide((self.width, self.height), sides);
        }
        Layout::new((self.width, self.height), top)
    }

    /// What others take at an edge of the screen, such as the status bar or the keyboard
    fn reserved(&self, side: &str) -> f64 {
        let all = self.tree.objects_of_type("reserve").into_iter();
        let all = all.filter(|r| !is(r, "dock") && self.is_about_us(text(r, "screen")));
        all.filter_map(|r| text(r, side).parse::<f64>().ok())
            .fold(0.0, f64::max)
    }

    /// Whether something that is about this `screen` is about the phone. Without one, it is about the main one.
    fn is_about_us(&self, screen: &str) -> bool {
        match screen {
            _ if !self.role.is_apart => true,
            "" => self.has_main(),
            screen => self.role.screen == screen,
        }
    }

    // -- What is where --------------------------------------------------------------------------

    fn home_dock(&self) -> Vec<String> {
        let most = self.home.dock_size.unwrap_or(IN_DOCK).min(IN_DOCK);
        let kept = self.kept.iter().flatten();
        let there = kept.filter(|k| self.app(k).is_some());
        there.take(most).cloned().collect()
    }

    fn home_pages(&self) -> Pages {
        let dock = self.home_dock();
        let apps = self.apps().into_iter().filter(|a| {
            let name = local(&a.id);
            !DESKTOP_ONLY.contains(&name) && !dock.iter().any(|d| d == name)
        });
        let of = |a: &crate::Object| (local(&a.id).to_owned(), text(a, "categories").to_owned());
        let apps: Vec<(String, String)> = apps.map(of).collect();
        let names: Vec<String> = apps.iter().map(|(name, _)| name.clone()).collect();
        let chosen = match &self.home.chosen {
            Some(chosen) => chosen.clone(),
            None => pages::usual(&apps),
        };
        pages::shown(&chosen, &names, self.layout().capacity())
    }

    /// The pages and the dock as one sees them, with the space for what someone moves
    fn arranged(&self) -> (Pages, Vec<String>) {
        let Some(carried) = &self.home.carried else {
            return (self.home_pages(), self.home_dock());
        };
        let (pages, mut dock) = (carried.pages.clone(), carried.dock.clone());
        match &carried.place {
            Target::Dock(at) => {
                dock.insert((*at).min(dock.len()), carried.tile.key().to_owned());
                (pages, dock)
            }
            Target::Page(page, at) => {
                let capacity = self.layout().capacity();
                let tile = carried.tile.clone();
                (pages::insert(pages, *page, *at, tile, capacity), dock)
            }
            Target::Join(_) => (pages, dock),
        }
    }

    /// The folder that is open, with where its apps are
    fn open_folder(&self, pages: &Pages) -> Option<(String, Vec<String>)> {
        let key = self.home.folder.as_deref()?;
        match pages.iter().flatten().find(|t| t.key() == key)? {
            Tile::Folder { name, apps } => Some((name.clone(), apps.clone())),
            Tile::App(_) => None,
        }
    }

    fn spot(&self, at: Point) -> Option<Spot> {
        let layout = self.layout();
        let (pages, dock) = self.arranged();
        if let Some((_, apps)) = self.open_folder(&pages) {
            let places = (0..apps.len()).map(|i| layout.in_folder(i, apps.len()));
            let mut places = places.enumerate();
            let (i, [x, y, width, _]) = places.find(|(_, area)| is_in(*area, at.x, at.y))?;
            return Some(Spot {
                tile: Tile::App(apps[i].clone()),
                row: Row::Folder,
                icon: pages::icon_in((x, y), width),
            });
        }
        if is_in(layout.dock, at.x, at.y) {
            let i = layout.dock_place((at.x, at.y), dock.len());
            let icon = layout.in_dock(i, dock.len());
            let is_near = layout.dock_way(icon, (at.x, at.y)) <= ICON;
            return Some(Spot {
                tile: Tile::App(dock.get(i).filter(|_| is_near)?.clone()),
                row: Row::Dock,
                icon,
            });
        }
        let i = layout.hit(at.x, at.y)?;
        Some(Spot {
            tile: pages.get(self.home.page)?.get(i)?.clone(),
            row: Row::Page,
            icon: layout.icon(i),
        })
    }

    /// Where the icon of an app is on the screen now, or that of its folder
    fn home_icon(&self, app: &str) -> Option<Area> {
        let layout = self.layout();
        let (pages, dock) = self.arranged();
        if let Some((_, apps)) = self.open_folder(&pages)
            && let Some(i) = apps.iter().position(|a| a == app)
        {
            let [x, y, width, _] = layout.in_folder(i, apps.len());
            return Some(pages::icon_in((x, y), width));
        }
        if let Some(i) = dock.iter().position(|d| d == app) {
            return Some(layout.in_dock(i, dock.len()));
        }
        let i = pages.get(self.home.page)?.iter().position(|t| t.has(app))?;
        Some(layout.icon(i))
    }

    /// The same for `from` of `?launch`, as an app that is opened comes out of its icon
    pub fn home_from(&self, app: &str) -> Option<String> {
        let area = self.home_icon(app).filter(|_| self.home.is_on)?;
        let [x, y, width, height] = self.seen_at_home(area);
        let (left, top) = self.place.on.corner;
        Some(format!(
            "{:.1} {:.1} {width:.1} {height:.1}",
            x + left,
            y + top
        ))
    }

    // -- Fingers --------------------------------------------------------------------------------

    /// Returns whether it was handled, or nothing if it wasn't about the home screen.
    pub fn home_event(
        &mut self,
        kind: &str,
        view: &str,
        props: &[Prop],
        now: Instant,
    ) -> Option<bool> {
        let seat = get(props, "seat");
        let value = get(props, "value").unwrap_or_default();
        match (kind, view) {
            ("change", PAGES) => {
                self.home.chosen = (!has(props, "unset")).then(|| pages::parse(value));
                return Some(true);
            }
            ("change", DOCK) => {
                self.home.dock_size = value.parse().ok();
                return Some(true);
            }
            _ if !self.home.is_on => return None,
            ("activate", "key" | "controller") => {
                self.open(false, seat);
                self.ask_windows("go-home", seat);
            }
            ("resize", VIEW) => {
                self.width = number(props, "width").unwrap_or(self.width);
                self.height = number(props, "height").unwrap_or(self.height);
            }
            ("press", "search-cancel") => self.open(false, seat),
            // It fills the screen, so there is nothing next to it.
            ("pointerdown", "screen") => {}
            ("change", NAME) => self.rename_folder(value),
            ("input", NAME) => {}
            ("pointerdown", VIEW) => return Some(self.press_home(props, now)),
            ("scroll", VIEW) => self.scroll_home(props, now),
            ("pointermove", VIEW) if self.is_pressing(props) => self.move_press(props, now),
            ("pointerup", VIEW) if self.is_pressing(props) => {
                self.move_press(props, now);
                self.release_press(now);
            }
            // These don't say whose they are. After a release, there is nothing left.
            ("lostpointercapture" | "pointercancel", VIEW) => self.cancel_press(now),
            (_, VIEW) => {}
            ("click" | "focus" | "keydown", view) => return self.tile_event(kind, view, props),
            _ => return None,
        }
        Some(true)
    }

    /// Someone with a controller or keys is at an icon.
    fn tile_event(&mut self, kind: &str, view: &str, props: &[Prop]) -> Option<bool> {
        let (row, number) = (view.strip_prefix("home-")?.strip_suffix("-seen")?).split_once('-')?;
        let row = match row {
            "app" | "folder" => Row::Page,
            "dock" => Row::Dock,
            "in" => Row::Folder,
            _ => return None,
        };
        let key = self.numbers.get(number.parse::<usize>().ok()?)?.clone();
        let (pages, _) = self.arranged();
        let page = pages.iter().position(|p| p.iter().any(|t| t.key() == key));
        let seat = get(props, "seat");
        let tile = match row {
            Row::Page => {
                let mut all = pages.iter().flatten();
                all.find(|t| t.key() == key)?.clone()
            }
            _ => Tile::App(key.clone()),
        };
        match (kind, get(props, "key").unwrap_or_default()) {
            ("focus", _) => {
                // The pages follow whoever goes through the icons.
                if let Some(page) = page.filter(|p| row == Row::Page && *p != self.home.page) {
                    self.turn_to(page);
                }
            }
            ("click", _) => match tile {
                Tile::App(app) => {
                    self.use_app(&app, seat);
                    self.home.folder = None;
                }
                Tile::Folder { .. } => self.home.folder = Some(key),
            },
            (_, "Escape") if self.home.folder.is_some() => self.home.folder = None,
            (_, "ContextMenu") => {
                let icon = self.home_icon(&key).unwrap_or_default();
                self.open_home_menu(&Spot { tile, row, icon }, seat);
            }
            _ => return Some(false),
        }
        Some(true)
    }

    fn is_pressing(&self, props: &[Prop]) -> bool {
        let press = self.home.press.as_ref();
        press.is_some_and(|p| !p.is_touchpad && p.seat.as_deref() == get(props, "seat"))
    }

    fn press_home(&mut self, props: &[Prop], now: Instant) -> bool {
        let at = self.point(props);
        let seat = get(props, "seat").map(str::to_owned);
        self.home.landing = None;
        if self.home.press.as_ref().is_some_and(|p| p.is_touchpad) {
            self.cancel_press(now);
        }
        match get(props, "button").unwrap_or("0") {
            "0" if self.home.press.is_none() => {}
            "2" => {
                if let Some(spot) = self.spot(at) {
                    self.open_home_menu(&spot, seat.as_deref());
                }
                return true;
            }
            _ => return true,
        }
        let (pages, _) = self.arranged();
        if let Some((_, apps)) = self.open_folder(&pages) {
            let [left, top, width, _] = self.layout().folder(apps.len());
            if is_in([left, top - pages::TITLE, width, pages::TITLE], at.x, at.y) {
                // Its name is a text field.
                return false;
            }
        }
        let shift = self.catch_pages(now);
        let is_moving = shift != 0.0;
        let on = self.spot(at).filter(|_| !is_moving);
        let mut track = Track::default();
        track.add(now, at);
        self.home.press = Some(Press {
            seat,
            from: at,
            at,
            track,
            way: if is_moving { Way::Sideways } else { Way::Open },
            holds_at: on.is_some().then(|| now + HOLD),
            on,
            shift,
            is_touchpad: false,
        });
        self.captures = true;
        true
    }

    /// What moves is stopped, and goes on with the finger. Returns how far it is from its place, if that is worth it.
    fn catch_pages(&mut self, now: Instant) -> f64 {
        let shift = self.home.offset(now);
        self.home.slide = None;
        if shift.abs() > MOVES { shift } else { 0.0 }
    }

    /// Two fingers on a touchpad move what one on the screen does. A wheel goes from page to page.
    fn scroll_home(&mut self, props: &[Prop], now: Instant) {
        let seat = get(props, "seat");
        let is_other = |p: &Press| !p.is_touchpad || p.seat.as_deref() != seat;
        if self.home.press.as_ref().is_some_and(is_other) {
            return;
        }
        match Scroll::of(&mirror::event(props)) {
            Scroll::Move(by) => {
                if self.home.press.is_none() {
                    self.put_touchpad(self.point(props), seat, now);
                }
                let at = self.home.press.as_ref().map_or(by, |p| Point {
                    x: p.at.x + by.x,
                    y: p.at.y + by.y,
                });
                self.move_press_to(at, now);
            }
            Scroll::End => self.release_press(now),
            Scroll::Momentum => {}
            Scroll::Turn(by) if self.home.folder.is_none() => {
                let step = self.home.wheel.turn(by, now);
                self.step_home(step, now);
            }
            Scroll::Turn(_) => {}
        }
    }

    fn put_touchpad(&mut self, at: Point, seat: Option<&str>, now: Instant) {
        self.home.landing = None;
        let shift = self.catch_pages(now);
        let mut track = Track::default();
        track.add(now, at);
        self.home.press = Some(Press {
            seat: seat.map(str::to_owned),
            from: at,
            at,
            track,
            way: if shift != 0.0 {
                Way::Sideways
            } else {
                Way::Open
            },
            on: None,
            holds_at: None,
            shift,
            is_touchpad: true,
        });
    }

    /// Go to the page after this one, or before it, as if someone had moved them there.
    fn step_home(&mut self, step: isize, now: Instant) {
        let last = self.arranged().0.len().saturating_sub(1);
        let old = self.home.page;
        let new = old.saturating_add_signed(step).min(last);
        if new != old {
            let offset = self.home.offset(now) + (new as f64 - old as f64) * self.width;
            self.home.page = new;
            self.home.slide = Some(Slide {
                since: now,
                offset,
                speed: 0.0,
            });
        }
    }

    fn move_press(&mut self, props: &[Prop], now: Instant) {
        self.move_press_to(self.point(props), now);
    }

    fn move_press_to(&mut self, to: Point, now: Instant) {
        let is_in_folder = self.home.folder.is_some();
        let Some(press) = &mut self.home.press else {
            return;
        };
        press.at = to;
        press.track.add(now, to);
        let moved = way(to.x - press.from.x, to.y - press.from.y);
        if press.way == Way::Open && moved != Way::Open {
            press.holds_at = None;
            press.way = if is_in_folder { Way::Nowhere } else { moved };
        } else if press.way == Way::Held && moved != Way::Open && self.home.carried.is_none() {
            self.lift();
        }
        if self.home.carried.is_some() {
            self.carry_home(to, now);
        }
    }

    fn release_press(&mut self, now: Instant) {
        if self.home.carried.is_some() {
            self.drop_home(now);
            self.home.press = None;
            return;
        }
        let count = self.arranged().0.len();
        let x = self.home.dragged(count);
        let Some(press) = self.home.press.take() else {
            return;
        };
        let speed = press.track.speed(now);
        let seat = press.seat.as_deref();
        match press.way {
            Way::Open if !press.is_touchpad => self.tap(&press, seat),
            Way::Sideways => self.settle_pages(x, speed.x, count, now),
            Way::Down if lands(press.at.y - press.from.y, speed.y) >= SEARCHES => {
                self.open(true, seat);
            }
            Way::Open | Way::Down | Way::Held | Way::Nowhere => {}
        }
    }

    /// Something else has taken the finger away.
    fn cancel_press(&mut self, now: Instant) {
        let count = self.arranged().0.len();
        let x = self.home.dragged(count);
        self.home.carried = None;
        if self
            .home
            .press
            .take()
            .is_some_and(|p| p.way == Way::Sideways)
        {
            self.settle_pages(x, 0.0, 0, now);
        }
    }

    /// The pages are `x` away from their place, and go on to one of them. With a `count` of 0, that is the same one.
    fn settle_pages(&mut self, x: f64, speed: f64, count: usize, now: Instant) {
        let old = self.home.page;
        let far = lands(x, speed);
        let new = match is_far(far, self.width) {
            true if far > 0.0 => old.saturating_sub(1),
            true => (old + 1).min(count.saturating_sub(1)),
            false => old,
        };
        let new = if count == 0 { old } else { new };
        self.home.page = new;
        self.home.slide = Some(Slide {
            since: now,
            offset: x + (new as f64 - old as f64) * self.width,
            speed,
        });
    }

    /// Go to a page without a finger that moves there.
    fn turn_to(&mut self, page: usize) {
        self.home.page = page;
        self.home.slide = None;
    }

    fn tap(&mut self, press: &Press, seat: Option<&str>) {
        let layout = self.layout();
        match press.on.as_ref().map(|s| &s.tile) {
            Some(Tile::App(app)) => {
                self.use_app(app, seat);
                self.home.folder = None;
            }
            Some(Tile::Folder { .. }) => {
                self.home.folder = press.on.as_ref().map(|s| s.tile.key().to_owned());
            }
            None if self.home.folder.is_some() => {
                let (pages, _) = self.arranged();
                let count = self.open_folder(&pages).map_or(0, |(_, apps)| apps.len());
                if !is_in(layout.folder(count), press.at.x, press.at.y) {
                    self.home.folder = None;
                }
            }
            None => {
                let (left, width) = layout.pages;
                let dots = [left, layout.dots, width, pages::DOTS];
                if is_in(dots, press.at.x, press.at.y) {
                    let last = self.arranged().0.len().saturating_sub(1);
                    let page = self.home.page;
                    self.turn_to(match press.at.x < left + width / 2.0 {
                        true => page.saturating_sub(1),
                        false => (page + 1).min(last),
                    });
                }
            }
        }
    }

    /// Show what an app has open, or start it. Nothing is minimized here, as one always sees only one.
    fn use_app(&mut self, app: &str, seat: Option<&str>) {
        let items = self.items();
        let item = items.iter().find(|i| i.app == app);
        match item.and_then(|i| i.windows.last()) {
            Some(window) => self.tell_window("activate", window, seat),
            // Once is enough.
            None if self.app(app).is_some_and(|a| is(a, "starting")) => {}
            None => self.launch(app, None, false, seat),
        }
    }

    /// Something has been held, or an app that is moved has been somewhere for long enough.
    pub fn tick_home(&mut self, now: Instant) {
        if self.home.landing.as_ref().is_some_and(|l| l.until <= now) {
            self.home.landing = None;
        }
        let press = self.home.press.as_mut();
        let held = press.filter(|p| p.holds_at.is_some_and(|at| at <= now));
        if let Some(press) = held {
            (press.holds_at, press.way) = (None, Way::Held);
            let (spot, seat) = (press.on.clone(), press.seat.clone());
            if let Some(spot) = spot {
                self.open_home_menu(&spot, seat.as_deref());
            }
        }
        let carried = self.home.carried.as_mut();
        if let Some((target, _)) = carried.and_then(|c| c.aim.take_if(|(_, at)| *at <= now)) {
            self.aim_counts(target);
        }
        let carried = self.home.carried.as_mut();
        if let Some((by, _)) = carried.and_then(|c| c.edge.take_if(|(_, at)| *at <= now)) {
            self.turn_with_carried(by, now);
        }
    }

    // -- Menus ----------------------------------------------------------------------------------

    fn view_of(&mut self, spot: &Spot) -> String {
        let number = self.number(spot.tile.key());
        let kind = match (&spot.tile, spot.row) {
            (Tile::Folder { .. }, _) => "folder",
            (_, Row::Page) => "app",
            (_, Row::Dock) => "dock",
            (_, Row::Folder) => "in",
        };
        format!("home-{kind}-{number}")
    }

    fn open_home_menu(&mut self, spot: &Spot, seat: Option<&str>) {
        let at = [val("at", self.view_of(spot))];
        let key = spot.tile.key().to_owned();
        if let Tile::App(_) = &spot.tile {
            return self.open_menu(&key, &at, seat);
        }
        let item = |does, label: &str| (Some(Does::Folder(does)), label.to_owned(), false);
        let all = [
            item(FolderDoes::Open, tr!("Open")),
            item(FolderDoes::Rename, tr!("Rename")),
            (None, String::new(), false),
            item(FolderDoes::Ungroup, tr!("Ungroup")),
        ];
        self.show_menu(&key, &all, &at, seat);
    }

    pub fn do_with_folder(&mut self, key: &str, does: FolderDoes) {
        match does {
            FolderDoes::Open | FolderDoes::Rename => {
                self.home.folder = Some(key.to_owned());
                self.home.is_naming = does == FolderDoes::Rename;
            }
            FolderDoes::Ungroup => {
                let capacity = self.layout().capacity();
                self.save_pages(pages::ungroup(self.home_pages(), key, capacity));
            }
        }
    }

    fn rename_folder(&mut self, new: &str) {
        let Some(key) = self.home.folder.clone() else {
            return;
        };
        let new = new.trim();
        let mut pages = self.home_pages();
        let folder = pages.iter_mut().flatten().find(|t| t.key() == key);
        if let Some(Tile::Folder { name, .. }) = folder
            && !new.is_empty()
            && name.as_str() != new
        {
            new.clone_into(name);
            self.save_pages(pages);
        }
    }

    /// What the menu of an app says about the dock here, if there is space for it
    pub fn home_dock_item(&self, app: &str) -> Option<(Option<Does>, String, bool)> {
        let dock = self.home_dock();
        let is_there = dock.iter().any(|d| d == app);
        let label = match is_there {
            true => tr!("Remove from Dock"),
            false if dock.len() < IN_DOCK => tr!("Add to Dock"),
            false => return None,
        };
        Some((Some(Does::Keep(!is_there)), label.to_owned(), false))
    }

    pub fn put_into_home_dock(&mut self, app: &str, is_in: bool) {
        let mut dock = self.home_dock();
        dock.retain(|d| d != app);
        if is_in && dock.len() < IN_DOCK {
            dock.push(app.to_owned());
        }
        self.save_home_dock(dock);
    }

    // -- Moving apps ----------------------------------------------------------------------------

    /// What was held is moved from now on.
    fn lift(&mut self) {
        let Some(press) = &self.home.press else {
            return;
        };
        let (from, spot) = (press.from, press.on.clone());
        let Some(Spot { tile, row, icon }) = spot else {
            return;
        };
        self.menu = None;
        self.out.batch(|em| em.destroy("popup", "menu"));
        let (pages, mut dock) = self.arranged();
        let key = tile.key().to_owned();
        let place = match row {
            Row::Dock => {
                let at = dock.iter().position(|d| *d == key);
                Target::Dock(at.unwrap_or(0))
            }
            Row::Page => {
                let (page, at) = pages::find(&pages, &key).unwrap_or_default();
                Target::Page(page, at)
            }
            // Next to its folder
            Row::Folder => {
                let folder = self.home.folder.take().unwrap_or_default();
                let (page, at) = pages::find(&pages, &folder).unwrap_or_default();
                Target::Page(page, at + 1)
            }
        };
        dock.retain(|d| *d != key);
        self.home.carried = Some(Carried {
            inside: Point {
                x: from.x - icon[0],
                y: from.y - icon[1],
            },
            pages: pages::without(pages, tile.apps()),
            dock,
            tile,
            place,
            joins: None,
            aim: None,
            edge: None,
        });
    }

    /// Where the middle of what is moved is, if the finger is there
    fn carried_middle(&self, finger: Point) -> Point {
        let inside = self.home.carried.as_ref().map(|c| c.inside);
        let inside = inside.unwrap_or_default();
        Point {
            x: finger.x - inside.x + ICON / 2.0,
            y: finger.y - inside.y + ICON / 2.0,
        }
    }

    /// Where it would go from there, if that is anywhere
    fn aim(&self, at: Point) -> Option<Target> {
        let carried = self.home.carried.as_ref()?;
        let layout = self.layout();
        let is_app = matches!(carried.tile, Tile::App(_));
        if layout.is_over_dock((at.x, at.y)) {
            let count = carried.dock.len();
            let has_space = is_app && count < IN_DOCK;
            return has_space.then(|| Target::Dock(layout.dock_place((at.x, at.y), count + 1)));
        }
        let page = self.home.page;
        let place = layout.nearest(at.x, at.y);
        let (pages, _) = self.arranged();
        let over = pages.get(page).and_then(|p| p.get(place));
        let over = over.filter(|t| t.key() != carried.tile.key());
        let icon = middle(layout.icon(place));
        let is_near = (icon.x - at.x).hypot(icon.y - at.y) <= NEAR;
        if let Some(over) = over.filter(|t| is_near && is_app && t.apps().len() < IN_FOLDER) {
            return Some(Target::Join(over.key().to_owned()));
        }
        let count = carried.pages.get(page).map_or(0, Vec::len);
        Some(Target::Page(page, place.min(count)))
    }

    fn carry_home(&mut self, finger: Point, now: Instant) {
        let aim = self.aim(self.carried_middle(finger));
        let layout = self.layout();
        let (left, width) = layout.pages;
        // The dock may be next to them.
        let is_in_dock = layout.dock[0] > left + width && layout.is_over_dock((finger.x, finger.y));
        let Some(carried) = &mut self.home.carried else {
            return;
        };
        let by = match finger.x {
            _ if is_in_dock => 0,
            x if x < left + EDGE => -1,
            x if x > left + width - EDGE => 1,
            _ => 0,
        };
        if by == 0 {
            carried.edge = None;
        } else if carried.edge.is_none_or(|(old, _)| old != by) {
            carried.edge = Some((by, now + TURNS));
        }
        let joins = match &aim {
            Some(Target::Join(key)) => Some(key),
            _ => None,
        };
        if joins != carried.joins.as_ref() {
            carried.joins = None;
        }
        let is_so = match (&aim, joins) {
            // Nothing can go there, so it would go back to the last place.
            (None, _) => true,
            (_, Some(_)) => carried.joins.is_some(),
            (Some(target), None) => *target == carried.place,
        };
        let wait = if joins.is_some() { JOINS } else { YIELDS };
        carried.aim = match (aim.filter(|_| !is_so), carried.aim.take()) {
            (Some(new), Some((old, at))) if new == old => Some((old, at)),
            (new, _) => new.map(|new| (new, now + wait)),
        };
    }

    fn aim_counts(&mut self, target: Target) {
        let Some(carried) = &mut self.home.carried else {
            return;
        };
        match target {
            Target::Join(key) => carried.joins = Some(key),
            place => (carried.place, carried.joins) = (place, None),
        }
    }

    /// It is held at the edge, so there is the next page. After the last one, there is a new one.
    fn turn_with_carried(&mut self, by: isize, now: Instant) {
        let page = self.home.page;
        let Some(carried) = &mut self.home.carried else {
            return;
        };
        let used = carried.pages.iter().rposition(|p| !p.is_empty());
        let last = used.map_or(0, |last| last + 1);
        let to = page.saturating_add_signed(by).min(last);
        if to == page {
            return;
        }
        // As long as it stays there, others follow.
        carried.edge = Some((by, now + TURNS));
        carried.place = Target::Page(to, carried.pages.get(to).map_or(0, Vec::len));
        (carried.aim, carried.joins) = (None, None);
        self.turn_to(to);
    }

    fn drop_home(&mut self, now: Instant) {
        let aim = self.home.carried.as_mut().and_then(|c| c.aim.take());
        // Nobody gets a folder who hasn't seen that there would be one.
        if let Some((place @ (Target::Page(..) | Target::Dock(_)), _)) = aim {
            self.aim_counts(place);
        }
        let layout = self.layout();
        let (mut pages, dock) = self.arranged();
        let Some(carried) = self.home.carried.take() else {
            return;
        };
        let key = carried.tile.key();
        let mut icon = None;
        if let Some(joins) = &carried.joins {
            let place = pages::find(&pages, joins);
            icon = place.map(|(_, at)| layout.icon(at));
            let name = self.folder_name(joins, key);
            pages = pages::join(carried.pages.clone(), joins, key, &name);
        } else if let Some(at) = dock.iter().position(|d| d == key) {
            icon = Some(layout.in_dock(at, dock.len()));
        } else if let Some((page, at)) = pages::find(&pages, key) {
            icon = (page == self.home.page).then(|| layout.icon(at));
        }
        self.home.landing = icon.map(|at| Landing {
            is_hidden: carried.joins.is_none(),
            tile: carried.tile.clone(),
            at,
            until: now + Duration::from_millis(LANDS.into()),
        });
        // The dock of a computer has it, too, so it only changes if something there does.
        let dock = if carried.joins.is_some() {
            carried.dock
        } else {
            dock
        };
        if dock != self.home_dock() {
            self.save_home_dock(dock);
        }
        self.save_pages(pages);
        let last = self.home_pages().len() - 1;
        if self.home.page > last {
            self.turn_to(last);
        }
    }

    /// What two apps have in common, for the name of a folder with them
    pub fn folder_name(&self, one: &str, other: &str) -> String {
        let has = |app: &str, wanted: &[&str]| {
            let categories = self.app(app).map_or("", |a| text(a, "categories"));
            categories.split_whitespace().any(|c| wanted.contains(&c))
        };
        let mut kinds = crate::draw::KINDS.iter().skip(1);
        let kind = kinds.find(|(.., wanted)| has(one, wanted) && has(other, wanted));
        kind.map_or(tr!("Folder"), |(name, ..)| tr_now!(name))
            .to_owned()
    }

    /// Those in the dock are the first ones that are kept in the one of a computer, so nothing is lost there.
    fn save_home_dock(&mut self, dock: Vec<String>) {
        let kept = self.kept.take().unwrap_or_default();
        let others = kept.into_iter().filter(|k| !dock.contains(k));
        let others: Vec<String> = others.collect();
        let count = dock.len();
        self.kept = Some(dock.into_iter().chain(others).collect());
        self.save_kept();
        self.home.dock_size = Some(count);
        let props = [val("value", count.to_string()), val("type", "number")];
        self.out.batch(|em| em.message("set", DOCK, &props));
    }

    fn save_pages(&mut self, mut pages: Pages) {
        pages.retain(|p| !p.is_empty());
        // Those that aren't there now, such as apps of another computer, come back where they were, more or less.
        let is_there = |app: &String| pages.iter().flatten().any(|t| t.has(app));
        let old = self.home.chosen.iter().flatten().flatten();
        let old = old.flat_map(|t| t.apps().iter().cloned());
        let gone: Vec<Tile> = old.filter(|a| !is_there(a)).map(Tile::App).collect();
        match pages.last_mut() {
            Some(last) => last.extend(gone),
            None => pages.push(gone),
        }
        let props = [val("value", pages::write(&pages)), val("type", "list")];
        self.out.batch(|em| em.message("set", PAGES, &props));
        self.home.chosen = Some(pages);
    }
}

#[cfg(test)]
mod tests;

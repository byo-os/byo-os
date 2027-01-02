//! `tab-view`: the documents of a window as tabs, above or next to what is in them, and all of them
//! at once as small pictures. See `TABS.md`.
//!
//! Each `tab` of the app becomes the page with what is in it. The bar with the titles is ours, made
//! of the props of the tabs. The overview has the same pages, only smaller, so it always shows them
//! as they are.

mod dragging;
mod drawing;

use std::collections::{HashMap, HashSet};
use std::io;

use byo::protocol::Prop;
use byo_kit::find::simplify;
use byo_kit::mirror;
use byo_kit::tr;

use crate::bars::{Answer, Em, Out, frame, get};
use crate::state::{Daemon, expansion_prefix, number};

/// In the IDs of all parts, to tell them from those of others
const MARK: &str = "-tv-";

/// How far the pointer moves until a tab does, and until it leaves the bar
const FAR: f64 = 4.0;
const OUT: f64 = 32.0;

/// Between two tabs, as in the classes
const GAP: f64 = 4.0;

/// How wide tabs are, as in the classes: pinned ones, and others at least and at most
const PINNED: f64 = 36.0;
const NARROW: f64 = 112.0;
const WIDE: f64 = 240.0;

/// How the bubble gets to the tab that was chosen. If it is chosen another way before that, it turns around
/// where it is.
const GLIDES: &str = "180ms ease-out";

const TYPE: &str = "application/x-byo-tab";

/// How long a tab takes to become a small picture of its window once it leaves the bar, and to become a tab again. The
/// others close the gap, or make space, meanwhile.
const LIFTS: &str = "180ms ease-out";
const SLIDES: &str = "150ms ease-out";

/// When a tab that goes back is in the bar again, and how long an app has to put one somewhere else, in milliseconds
const HOME: &str = "200";
const WAITS: &str = "1500";

/// The picture is at most this large, and the pointer stays at least this far away from its right edge.
const SMALL: (f64, f64) = (320.0, 240.0);
const INSIDE: f64 = 24.0;

/// How long one that is loading gets fainter, and then stronger again
const PULSE: &str = "600";

/// In the overview: how wide pictures are at least and at most, and how much is between them
const LEAST: f64 = 200.0;
const MOST: f64 = 340.0;
const BETWEEN: f64 = 24.0;

/// The corners of pictures, and how much around them is covered so that they are round. It takes 0.41 of
/// the radius.
const ROUND: f64 = 12.0;
const COVER: f64 = 5.0;

/// The title below a picture, with the space between them
const TITLE: f64 = 28.0;

/// How high the row with the search field is, until we know it
const SEARCH: f64 = 60.0;

/// How long pictures take to become a page or the other way around, and after which time nobody sees a difference
/// any more, in milliseconds. The others come from a bit further down.
const FLIES: &str = "280ms ease-out";
const LANDS: &str = "310";
const DRIFT: f64 = 14.0;

/// Pictures that go to another place, such as when one before them was closed
const MOVES: &str = "220ms ease-out";

struct Tab {
    id: String,
    /// What the app calls it
    name: String,
    prefix: String,
    props: HashMap<String, String>,
}

impl Tab {
    fn get(&self, name: &str) -> &str {
        self.props.get(name).map_or("", String::as_str)
    }

    fn is(&self, name: &str) -> bool {
        self.props.get(name).is_some_and(|v| v != "false")
    }

    fn part(&self, name: &str) -> String {
        format!("{}{MARK}{name}", self.prefix)
    }
}

/// What is there instead of a tab that has left the bar: the tab as it was if it is over a bar, and otherwise a small
/// picture of its window
#[derive(Debug, Clone, Default)]
struct Card {
    /// Where in the tab it was pressed, and how large that is
    grip: (f64, f64),
    size: (f64, f64),
    /// Where the pointer is
    at: (f64, f64),
    /// The left upper corner of the tab in the bar
    home: (f64, f64),
    is_over: bool,
    /// It was let go in its own bar, and has its place there.
    is_dropped: bool,
}

impl Card {
    /// Where it is, seen from the pointer, and how large it is, if the picture of a page is as large as `picture`
    fn look(&self, picture: Option<(f64, f64)>) -> Look {
        let ((x, y), height) = (self.grip, self.size.1);
        match picture.filter(|_| !self.is_over) {
            Some((wide, high)) => Look {
                at: (-x.min(wide - INSIDE).max(0.0), -y),
                size: (wide, high + height),
                is_picture: true,
            },
            None => Look {
                at: (-x, -y),
                size: self.size,
                is_picture: false,
            },
        }
    }

    /// As it is in the bar
    fn at_home(&self) -> Look {
        Look {
            at: self.home,
            size: self.size,
            is_picture: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Look {
    at: (f64, f64),
    size: (f64, f64),
    is_picture: bool,
}

impl Look {
    /// The same on the screen, if the pointer is there
    fn seen_from(self, (x, y): (f64, f64)) -> Self {
        Self {
            at: (self.at.0 + x, self.at.1 + y),
            ..self
        }
    }

    /// The same as classes, for where something comes from
    fn enter(self) -> Prop {
        let ((x, y), (width, height)) = (self.at, self.size);
        let classes = format!(
            "translate-x-[{x:.1}px] translate-y-[{y:.1}px] w-[{width:.1}px] h-[{height:.1}px]"
        );
        Prop::val("enter", classes)
    }
}

/// A tab that was let go. It is still where that was until the app has put it somewhere else, or on its way back.
struct Ghost {
    tab: String,
    card: Card,
    step: f64,
    is_home: bool,
}

/// How many places further the tab in some place is drawn. One of them may be `away`, whose gap is closed, and there may
/// be space before the one at `gap`.
fn moved_by(at: usize, away: Option<usize>, gap: Option<usize>) -> f64 {
    if away == Some(at) {
        return 0.0;
    }
    let without = |place: usize| place - usize::from(away.is_some_and(|away| away < place));
    let own = without(at);
    let is_after = gap.is_some_and(|gap| without(gap) <= own);
    (own + usize::from(is_after)) as f64 - at as f64
}

/// A tab that someone has pressed, and maybe moves
struct Held {
    tab: String,
    seat: Option<Prop>,
    from: (f64, f64),
    /// Where it was let go
    end: Option<(f64, f64)>,
    /// How far it is to the next one
    step: f64,
    at: usize,
    /// The first and the last place that it can have. Pinned ones stay before the others.
    ends: (usize, usize),
    /// How far it is from its place
    by: f64,
    is_moving: bool,
    /// It has left the bar, and can go anywhere.
    is_dragged: bool,
    card: Card,
}

impl Held {
    fn to(&self) -> usize {
        let to = self.at as f64 + (self.by / self.step).round();
        to.clamp(self.ends.0 as f64, self.ends.1 as f64) as usize
    }

    /// Where the tab in some place is drawn instead
    fn shift(&self, at: usize) -> f64 {
        if !self.is_moving || self.is_dragged {
            return 0.0;
        }
        let to = self.to();
        if at == self.at {
            let least = self.ends.0 as f64 - self.at as f64;
            let most = self.ends.1 as f64 - self.at as f64;
            self.by.clamp(least * self.step, most * self.step)
        } else if self.at < at && at <= to {
            -self.step
        } else if to <= at && at < self.at {
            self.step
        } else {
            0.0
        }
    }
}

struct View {
    prefix: String,
    props: HashMap<String, String>,
    /// In the order in which they came
    tabs: Vec<Tab>,
    /// Unless the app says it itself
    order: Vec<String>,
    active: String,
    /// All tabs are shown at once, or only those that someone looks for.
    is_open: bool,
    query: String,
    /// Of the pages
    size: (f64, f64),
    /// The parts that the pointer is on
    hover: HashSet<String>,
    held: Option<Held>,
    /// Where something would go that is dragged over it, and how much space that needs
    gap: Option<usize>,
    room: f64,
    /// Someone drags a tab, so the others move to their places.
    slides: bool,
    ghost: Option<Ghost>,
    /// The active tab, if someone wants to close it, and who that is
    closing: Option<(String, Option<Prop>)>,
    /// The tab that there is a menu of
    menu: Option<String>,
    is_faint: bool,
    is_pulsing: bool,
    /// Tabs came or went since it was drawn.
    is_old: bool,
    /// The bar gets the keys of someone.
    has_focus: bool,
    /// It was reached with a controller, and the compositor shows that around it.
    is_directed: bool,
    /// Tabs look like folders in the theme, and nothing about them moves.
    is_folders: bool,
    /// How wide the part of the bar with the tabs is
    strip: f64,
    /// Another tab was chosen, so people should see where the bubble goes.
    glides: bool,
    flight: Flight,
}

/// What moves between the overview and a page. While the overview is open, places are only changed with transforms,
/// and what they change from is what they were before, so all of it can turn around at any time.
#[derive(Default)]
struct Flight {
    /// It has begun, and isn't over yet.
    is_on: bool,
    /// The tabs whose pages are on the way, in one direction or the other
    tabs: Vec<String>,
    /// The one that becomes the whole page, if the overview closes
    whole: Option<String>,
    /// A tab that is new since the overview was opened
    fresh: Option<String>,
    /// How many tabs there were at most since then. Pictures keep their size if some are closed.
    most: usize,
    /// How far the overview is scrolled, and how far it was when it opened
    scroll: f64,
    base: f64,
    /// How high the row with the search field is
    search: f64,
    /// The window has another size. Things are just where they belong then.
    is_still: bool,
}

#[derive(Default)]
pub struct Tabs {
    /// Of the theme
    is_folders: bool,
    views: HashMap<String, View>,
    /// Which one a tab is in
    places: HashMap<String, String>,
    /// By the start of the IDs of their parts
    prefixes: HashMap<String, String>,
    /// What is in the `app-actions` of each view
    told: HashMap<String, (String, Vec<Prop>)>,
}

fn class(class: impl Into<String>) -> Prop {
    Prop::val("class", class.into())
}

fn px(name: &'static str, value: f64) -> Prop {
    Prop::val(name, format!("{value:.2}"))
}

fn hidden(is_hidden: bool, look: &str) -> Prop {
    class(if is_hidden { "hidden" } else { look })
}

fn text(em: &mut Em, id: &str, content: &str, look: &str) -> io::Result<()> {
    let props = [Prop::val("content", content.to_owned()), class(look)];
    em.upsert("text", id, &props)
}

fn icon(em: &mut Em, id: &str, name: &str, size: &'static str, look: &str) -> io::Result<()> {
    let props = [
        Prop::val("name", name.to_owned()),
        Prop::val("size", size),
        class(look),
    ];
    em.upsert("icon", id, &props)
}

fn local(id: &str) -> &str {
    id.rsplit(':').next().unwrap_or(id)
}

fn client(id: &str) -> &str {
    id.split_once(':').map_or("", |i| i.0)
}

/// Whether the tabs of another view can come to this one
fn is_beside((id, view): (&str, &View), (other_id, other): (&str, &View)) -> bool {
    id != other_id
        && client(id) == client(other_id)
        && other.is("detachable")
        && view.get("group") == other.get("group")
}

/// In a sequence of its own, so that the next key already goes there
fn focus(out: Out, id: &str, seat: &Option<Prop>) -> io::Result<()> {
    frame(out, |em| em.message("focus", id, seat.as_slice()))
}

fn seat_of(props: &[Prop]) -> Option<Prop> {
    get(props, "seat").map(|s| Prop::val("seat", s.to_owned()))
}

/// How large pictures in the overview are, for pages of a size
fn picture((width, height): (f64, f64), count: usize) -> (f64, f64) {
    let space = (width - 2.0 * BETWEEN).max(1.0);
    let fit = ((space + BETWEEN) / (LEAST + BETWEEN)).floor().max(1.0);
    // Few are larger.
    let columns = fit.min((count as f64).sqrt().ceil().max(2.0));
    let wide = ((space - BETWEEN * (columns - 1.0)) / columns).clamp(1.0, MOST);
    // Whole pixels, so that the frame fits
    let wide = wide.floor().max(1.0);
    (wide, (wide * height / width.max(1.0)).floor())
}

/// How many pictures are next to each other
fn columns(width: f64, wide: f64) -> usize {
    ((width - BETWEEN) / (wide + BETWEEN)).floor().max(1.0) as usize
}

/// Where one of the pictures is. Each row is in the middle.
fn place(at: usize, count: usize, width: f64, (wide, high): (f64, f64)) -> (f64, f64) {
    let columns = columns(width, wide);
    let row = at / columns;
    let in_row = count.saturating_sub(row * columns).clamp(1, columns);
    let left = (width - in_row as f64 * (wide + BETWEEN) + BETWEEN) / 2.0;
    let x = left + (at % columns) as f64 * (wide + BETWEEN);
    let y = BETWEEN + row as f64 * (high + TITLE + BETWEEN);
    (x.round(), y.round())
}

/// How wide a tab that isn't pinned is in the bar
fn tab_width(strip: f64, pinned: usize, others: usize) -> f64 {
    let gaps = GAP * (pinned + others).saturating_sub(1) as f64;
    let space = strip - gaps - PINNED * pinned as f64;
    (space / others.max(1) as f64).clamp(NARROW, WIDE)
}

/// What a key does
#[derive(Debug, PartialEq)]
enum Act {
    Step(i64),
    /// The first is 0.
    Go(usize),
    Last,
    Overview,
    Leave,
}

fn act(props: &[Prop]) -> Option<Act> {
    let has = |name: &str| props.iter().any(|p| p.key() == name);
    let (ctrl, meta) = (has("mod-ctrl"), has("mod-meta"));
    let (shift, command) = (has("mod-shift"), ctrl || meta);
    let (key, code) = (get(props, "key")?, get(props, "code").unwrap_or_default());
    if has("mod-alt") {
        return None;
    }
    match (key, code) {
        ("Escape", _) if !command && !shift => Some(Act::Leave),
        ("Tab", _) if ctrl => Some(Act::Step(if shift { -1 } else { 1 })),
        ("PageDown", _) if ctrl && !shift => Some(Act::Step(1)),
        ("PageUp", _) if ctrl && !shift => Some(Act::Step(-1)),
        (_, "BracketRight") if meta && shift => Some(Act::Step(1)),
        (_, "BracketLeft") if meta && shift => Some(Act::Step(-1)),
        (_, "Backslash") if command && shift => Some(Act::Overview),
        // The last one is 9, however many there are.
        ("9", _) if command && !shift => Some(Act::Last),
        (key, _) if command && !shift => {
            let digit = key.parse::<usize>().ok()?;
            (1..9).contains(&digit).then(|| Act::Go(digit - 1))
        }
        _ => None,
    }
}

/// Arrows go to the next tab if the bar itself has the focus.
fn neighbor(is_vertical: bool, props: &[Prop]) -> Option<isize> {
    let mods = ["mod-ctrl", "mod-alt", "mod-meta", "mod-shift"];
    if props.iter().any(|p| mods.contains(&p.key())) {
        return None;
    }
    match (get(props, "key")?, is_vertical) {
        ("ArrowRight", false) | ("ArrowDown", true) => Some(1),
        ("ArrowLeft", false) | ("ArrowUp", true) => Some(-1),
        _ => None,
    }
}

impl View {
    fn get(&self, name: &str) -> &str {
        self.props.get(name).map_or("", String::as_str)
    }

    fn is(&self, name: &str) -> bool {
        self.props.get(name).is_some_and(|v| v != "false")
    }

    fn part(&self, name: &str) -> String {
        format!("{}{MARK}{name}", self.prefix)
    }

    fn is_vertical(&self) -> bool {
        self.get("orientation") == "vertical"
    }

    fn tab(&self, name: &str) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.name == name)
    }

    /// All tabs as they are shown: those that are pinned first, and new ones last
    fn list(&self) -> Vec<&Tab> {
        let order: Vec<&str> = match self.props.get("order") {
            Some(order) => order.split_whitespace().collect(),
            None => self.order.iter().map(String::as_str).collect(),
        };
        let place = |tab: &&Tab| {
            let at = order.iter().position(|name| *name == tab.name);
            (!tab.is("pinned"), at.unwrap_or(usize::MAX))
        };
        let mut tabs: Vec<&Tab> = self.tabs.iter().collect();
        tabs.sort_by_key(place);
        tabs
    }

    fn active(&self) -> &str {
        let name = self.props.get("active").unwrap_or(&self.active);
        match self.tab(name) {
            Some(tab) => &tab.name,
            None => self.list().first().map_or("", |t| t.name.as_str()),
        }
    }

    fn is_found(&self, tab: &Tab) -> bool {
        let label = simplify(tab.get("label"));
        let query = simplify(&self.query);
        query.split_whitespace().all(|word| label.contains(word))
    }

    /// One tab isn't worth a bar.
    fn has_bar(&self) -> bool {
        let has = match self.get("bar") {
            "always" => true,
            "never" => false,
            _ => self.tabs.len() > 1,
        };
        // Otherwise it only fades, so that pages keep their size.
        has && !(self.is_open && self.is_folders)
    }

    fn is_bubble(&self) -> bool {
        self.get("variant") == "bubble" && !self.is_folders
    }

    /// The overview is open, and isn't about to close.
    fn stays_open(&self) -> bool {
        self.is_open && self.flight.whole.is_none()
    }

    /// The tabs that there are pictures of, in their order
    fn pictured(&self) -> Vec<&Tab> {
        let mut tabs = self.list();
        tabs.retain(|t| self.is_found(t));
        tabs
    }

    fn picture(&self) -> (f64, f64) {
        picture(self.size, self.flight.most.max(self.tabs.len()))
    }

    /// Where the picture of a tab is in the overview
    fn place(&self, name: &str) -> (f64, f64) {
        let mut tabs = self.pictured();
        // One that wasn't found is where it will be without a search.
        if !tabs.iter().any(|t| t.name == name) {
            tabs = self.list();
        }
        let at = tabs.iter().position(|t| t.name == name).unwrap_or(0);
        let (x, y) = place(at, tabs.len(), self.size.0, self.picture());
        (x, y + self.flight.search)
    }

    /// How high all of the overview is
    fn extent(&self) -> f64 {
        let (wide, high) = self.picture();
        let rows = self.pictured().len().div_ceil(columns(self.size.0, wide));
        self.flight.search + BETWEEN + rows as f64 * (high + TITLE + BETWEEN)
    }

    fn scrolled(&self) -> f64 {
        let most = (self.extent() - self.size.1).max(0.0);
        self.flight.scroll.clamp(0.0, most)
    }

    /// How far the overview has to be scrolled for the picture of a tab to be in the middle, if it can't be seen
    /// otherwise
    fn scroll_for(&self, name: &str) -> f64 {
        let (high, y) = (self.picture().1, self.place(name).1);
        if y + high + TITLE <= self.size.1 {
            return 0.0;
        }
        let top = self.flight.search;
        let middle = top + (self.size.1 - top) / 2.0;
        let most = (self.extent() - self.size.1).max(0.0);
        (y + high / 2.0 - middle).clamp(0.0, most).round()
    }

    /// Whether the page of a tab is on its way
    fn flies(&self, name: &str) -> bool {
        self.flight.tabs.iter().any(|t| t == name)
    }

    /// How something as large as a page gets from the top left to where the picture of a tab is, in an overview
    /// that is scrolled by `by`
    fn shrunk(&self, name: &str, by: f64) -> [Prop; 3] {
        let ((width, height), (wide, high)) = (self.size, self.picture());
        let (x, y) = self.place(name);
        [
            px("translate-start", x + (wide - width) / 2.0),
            px("translate-y", y - by + (high - height) / 2.0),
            Prop::val("scale", format!("{:.4}", wide / width.max(1.0))),
        ]
    }

    /// How opaque something is that comes with the overview, and goes with it
    fn fades(&self) -> &'static str {
        match self.stays_open() {
            true => "opacity-100",
            false => "opacity-0",
        }
    }

    /// The tab that someone moves along the bar
    fn sliding(&self) -> Option<&Held> {
        let held = self.held.as_ref();
        held.filter(|h| h.is_moving && !h.is_dragged)
    }

    /// The tab that isn't in the bar, and how far it was to the next one
    fn away(&self) -> Option<(&str, f64)> {
        let held = self.held.as_ref();
        let held = held.filter(|h| h.is_dragged && !h.card.is_dropped);
        let held = held.map(|h| (h.tab.as_str(), h.step));
        held.or_else(|| self.ghost.as_ref().map(|g| (g.tab.as_str(), g.step)))
    }

    fn is_away(&self, name: &str) -> bool {
        self.away().is_some_and(|(away, _)| away == name)
    }

    /// Where the tab in some place is drawn instead
    fn shift(&self, at: usize) -> f64 {
        if let Some(held) = self.sliding() {
            return held.shift(at);
        }
        let away = self.away();
        let step = away.map_or(self.room, |(_, step)| step);
        let place = away.and_then(|(name, _)| self.index(name));
        moved_by(at, place, self.gap) * step
    }

    fn index(&self, name: &str) -> Option<usize> {
        self.list().iter().position(|t| t.name == name)
    }

    /// Where a tab would go that is dragged over a part of the bar. `step` is how much space it needs.
    fn gap_at(&self, part: &str, step: f64, props: &[Prop]) -> usize {
        let (place, size) = match self.is_vertical() {
            true => ("y", "height"),
            false => ("x", "width"),
        };
        let side = |name| get(props, name).and_then(number).unwrap_or(0.0);
        let (place, tabs) = (side(place), self.list());
        let below = part.strip_prefix("i-").and_then(|name| self.index(name));
        match below {
            // It is still there, though one can't see it.
            Some(at) if self.is_away(&tabs[at].name) => return self.gap.unwrap_or(at),
            Some(at) if place > side(size) / 2.0 => return at + 1,
            Some(at) => return at,
            None => {}
        }
        let pinned = tabs.iter().filter(|t| t.is("pinned")).count();
        let others = tab_width(self.strip, pinned, tabs.len() - pinned);
        let (mut end, mut gap) = (0.0, 0);
        for (at, tab) in tabs.iter().enumerate() {
            if self.is_away(&tab.name) {
                continue;
            }
            let long = match (self.is_vertical(), tab.is("pinned")) {
                (true, _) => step - GAP,
                (_, true) => PINNED,
                _ => others,
            };
            if place > end + long / 2.0 {
                gap = at + 1;
            }
            end += long + GAP;
        }
        // The others have just made space there.
        self.gap.filter(|_| place < end + step).unwrap_or(gap)
    }

    /// How large the page is in the picture of a window, if that is known
    fn small(&self) -> Option<(f64, f64)> {
        let (width, height) = self.size;
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let scale = (SMALL.0 / width).min(SMALL.1 / height).min(1.0);
        let side = |length: f64| (length * scale).round().max(1.0);
        Some((side(width), side(height)))
    }

    /// Everything that isn't in slots, as it is now
    fn redraw(&self, em: &mut Em) -> io::Result<()> {
        em.patch_with("view", &self.part("root"), &self.root_props(), |em| {
            self.draw(em, false)
        })?;
        let mut tabs = self.tabs.iter();
        tabs.try_for_each(|tab| self.draw_page(em, tab, false))
    }

    /// Only a tab in the bar
    fn redraw_item(&self, em: &mut Em, name: &str) -> io::Result<()> {
        let mut tabs = self.list().into_iter().enumerate();
        match tabs.find(|(_, t)| t.name == name) {
            Some((at, tab)) => self.draw_item(em, at, tab),
            None => Ok(()),
        }
    }

    /// Have a timer while something is loading.
    fn pulse(&mut self, em: &mut Em) -> io::Result<()> {
        let is_loading = self.tabs.iter().any(|t| t.is("loading"));
        if is_loading == self.is_pulsing {
            return Ok(());
        }
        self.is_pulsing = is_loading;
        match is_loading {
            true => em.upsert("timer", &self.part("pulse"), &[Prop::val("delay", PULSE)]),
            false => {
                self.is_faint = false;
                em.destroy("timer", &self.part("pulse"))
            }
        }
    }

    /// Nothing is on its way any more.
    fn settle(&mut self) {
        self.flight.is_on = false;
        self.flight.tabs.clear();
        self.flight.whole = None;
    }

    /// Have a timer for when everything has got where it belongs.
    fn land(&self, em: &mut Em) -> io::Result<()> {
        em.upsert("timer", &self.part("landed"), &[Prop::val("delay", LANDS)])
    }

    /// The overview is gone, and there is a page that can be used.
    fn finish(&mut self, em: &mut Em) -> io::Result<()> {
        self.settle();
        self.is_open = false;
        self.query.clear();
        self.hover.clear();
        em.destroy("text-field", &self.part("find"))?;
        self.redraw(em)
    }

    /// Everything, at once where it belongs
    fn redraw_still(&mut self, em: &mut Em) -> io::Result<()> {
        self.flight.is_still = true;
        let result = self.redraw(em);
        self.flight.is_still = false;
        result
    }

    /// The names of all, with one of them in another place
    fn moved(&self, name: &str, to: usize) -> Vec<String> {
        let tabs = self.list().into_iter().map(|t| t.name.clone());
        let mut names: Vec<String> = tabs.filter(|n| n != name).collect();
        names.insert(to.min(names.len()), name.to_owned());
        names
    }

    /// Where a tab can go: the pinned ones are together.
    /// Others came or went while someone holds a tab, so it has another place.
    fn find_held(&mut self) {
        let Some(name) = self.held.as_ref().map(|h| h.tab.clone()) else {
            return;
        };
        let (at, ends) = (self.index(&name), self.ends(&name));
        if let (Some(held), Some(at)) = (&mut self.held, at) {
            (held.at, held.ends) = (at, ends);
        }
    }

    fn ends(&self, name: &str) -> (usize, usize) {
        let pinned = self.tabs.iter().filter(|t| t.is("pinned")).count();
        match self.tab(name).is_some_and(|t| t.is("pinned")) {
            true => (0, pinned.saturating_sub(1)),
            false => (pinned, self.tabs.len().saturating_sub(1).max(pinned)),
        }
    }
}

impl Tabs {
    pub fn is_ours(kind: &str) -> bool {
        matches!(kind, "tab-view" | "tab")
    }

    /// The theme can want tabs that look like folders, which are as they were on old computers in all other
    /// ways, too.
    pub fn set_folders(&mut self, out: Out, is_folders: bool) -> io::Result<()> {
        if self.is_folders == is_folders {
            return Ok(());
        }
        self.is_folders = is_folders;
        for view in self.views.values_mut() {
            view.is_folders = is_folders;
            view.glides = false;
            // If it is about to close, there is a timer that ends that.
            if view.stays_open() {
                view.settle();
            }
            frame(out, |em| {
                if view.get("variant") == "bubble" && is_folders {
                    for part in ["glider", "backnew", "backall", "backadd"] {
                        em.destroy("view", &view.part(part))?;
                    }
                }
                view.redraw(em)
            })?;
        }
        Ok(())
    }

    pub fn expand(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        seq: u64,
        id: &str,
        props: HashMap<String, String>,
    ) -> io::Result<()> {
        if props.get("kind").is_some_and(|k| k == "tab") {
            return self.expand_tab(out, daemon, seq, id, props);
        }
        let prefix = expansion_prefix(id);
        self.prefixes.insert(prefix.clone(), id.to_owned());
        let is_folders = self.is_folders;
        let view = self.views.entry(id.to_owned()).or_insert_with(|| View {
            prefix,
            props: HashMap::new(),
            tabs: Vec::new(),
            order: Vec::new(),
            active: String::new(),
            is_open: false,
            query: String::new(),
            size: (0.0, 0.0),
            hover: HashSet::new(),
            held: None,
            gap: None,
            room: 0.0,
            slides: false,
            ghost: None,
            closing: None,
            menu: None,
            is_faint: false,
            is_pulsing: false,
            is_old: false,
            has_focus: false,
            is_directed: false,
            is_folders,
            strip: 0.0,
            glides: false,
            flight: Flight {
                search: SEARCH,
                ..Flight::default()
            },
        });
        let before = view.active().to_owned();
        view.props = props;
        let is_other = view.active() != before;
        view.glides |= is_other;
        frame(out, |em| {
            em.expanded_with(seq, |em| {
                em.upsert_with("view", &view.part("root"), &view.root_props(), |em| {
                    view.draw(em, true)
                })
            })?;
            let mut tabs = view.tabs.iter();
            tabs.try_for_each(|tab| view.draw_page(em, tab, false))?;
            if !view.tabs.is_empty() && view.active() != before {
                let item = view.part(&format!("i-{}", view.active()));
                em.message("reveal", &item, &[])?;
            }
            Ok(())
        })?;
        match is_other {
            true => self.follow_active(out, daemon, id),
            false => Ok(()),
        }
    }

    /// If the overview is about to close, it does so with the active tab, whenever the app says which that is. A
    /// new one closes it, too.
    fn follow_active(&mut self, out: Out, daemon: &mut Daemon, id: &str) -> io::Result<()> {
        let Some(view) = self.views.get(id).filter(|v| v.is_open) else {
            return Ok(());
        };
        let name = view.active().to_owned();
        if view.stays_open() && view.flight.fresh.as_ref() != Some(&name) {
            return Ok(());
        }
        self.show_all(out, daemon, id, false, Some(&name), None)
            .map(|_| ())
    }

    fn expand_tab(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        seq: u64,
        id: &str,
        props: HashMap<String, String>,
    ) -> io::Result<()> {
        let inside = props.get("in").filter(|i| self.views.contains_key(*i));
        let inside = inside.cloned();
        // It may have been in another one before.
        if self.places.get(id) != inside.as_ref() {
            self.leave(out, id)?;
        }
        let Some(view) = inside.as_ref().and_then(|i| self.views.get_mut(i)) else {
            return frame(out, |em| em.expanded_with(seq, |_| Ok(())));
        };
        self.places
            .insert(id.to_owned(), inside.clone().unwrap_or_default());
        let name = local(id).to_owned();
        let at = view.tabs.iter().position(|t| t.id == id);
        let is_other = match at {
            Some(at) => {
                let was_pinned = view.tabs[at].is("pinned");
                view.tabs[at].props = props;
                was_pinned != view.tabs[at].is("pinned")
            }
            None => {
                let first = view.tabs.is_empty();
                view.tabs.push(Tab {
                    id: id.to_owned(),
                    name: name.clone(),
                    prefix: expansion_prefix(id),
                    props,
                });
                if !view.order.contains(&name) {
                    view.order.push(name.clone());
                }
                if first && view.active.is_empty() {
                    view.active.clone_from(&name);
                }
                if view.is_open {
                    view.flight.most = view.flight.most.max(view.tabs.len());
                    view.flight.fresh = Some(name.clone());
                    view.flight.tabs.push(name.clone());
                }
                true
            }
        };
        // The bubble goes with its tab if others make it smaller.
        view.glides &= !is_other;
        if is_other {
            view.find_held();
        }
        if at.is_none() {
            // It may be the one that there was space for.
            view.slides = false;
            if view.away().is_none() {
                view.gap = None;
            }
        }
        let comes = at.is_none() && view.is_open && !view.is_folders;
        frame(out, |em| {
            if let Some(tab) = view.tab(&name) {
                em.expanded_with(seq, |em| view.draw_page(em, tab, true))?;
            }
            view.pulse(em)?;
            if comes {
                view.land(em)?;
            }
            match is_other {
                true => Ok(()),
                false => view.redraw_item(em, &name),
            }
        })?;
        view.is_old |= is_other;
        match inside.filter(|_| at.is_none()) {
            Some(view) => self.follow_active(out, daemon, &view),
            None => Ok(()),
        }
    }

    /// A tab isn't in its view any more.
    fn leave(&mut self, out: Out, id: &str) -> io::Result<()> {
        let Some(view) = self.places.remove(id).and_then(|v| self.views.get_mut(&v)) else {
            return Ok(());
        };
        let name = local(id);
        view.tabs.retain(|t| t.id != id);
        view.order.retain(|n| n != name);
        view.hover
            .retain(|h| h.split_once('-').map(|h| h.1) != Some(name));
        let held = view.held.take_if(|h| h.tab == name);
        let ghost = view.ghost.take_if(|g| g.tab == name);
        view.find_held();
        if held.is_some() || ghost.is_some() {
            view.gap = None;
        }
        view.slides = false;
        view.glides = false;
        view.flight.tabs.retain(|t| t != name);
        // The others move up from where they are.
        if view.stays_open() {
            view.settle();
        }
        frame(out, |em| {
            if held.is_some_and(|h| h.is_dragged && h.end.is_none()) {
                em.destroy("drag", &view.part("drag"))?;
            }
            if ghost.is_some() {
                view.destroy_ghost(em)?;
            }
            em.destroy("view", &view.part(&format!("i-{name}")))?;
            view.pulse(em)
        })?;
        view.is_old = true;
        Ok(())
    }

    /// Draw views whose tabs came or went. If there are many at once, that is only done after the last of them.
    pub fn redraw_old(&mut self, out: Out) -> io::Result<()> {
        for view in self.views.values_mut().filter(|v| v.is_old) {
            view.is_old = false;
            frame(out, |em| view.redraw(em))?;
        }
        Ok(())
    }

    /// Several objects are about to go. Nothing has to be said about tabs whose view is one of them.
    pub fn forget<'a>(&mut self, out: Out, ids: impl Iterator<Item = &'a str>) -> io::Result<()> {
        for id in ids {
            let Some(view) = self.views.remove(id) else {
                continue;
            };
            self.prefixes.remove(&view.prefix);
            self.places.retain(|_, view| view != id);
            // These aren't in it.
            frame(out, |em| {
                if view.menu.is_some() {
                    em.destroy("popup", &view.part("menu"))?;
                }
                if view.held.as_ref().is_some_and(|h| h.is_dragged) {
                    em.destroy("drag", &view.part("drag"))?;
                }
                if view.ghost.is_some() {
                    view.destroy_ghost(em)?;
                }
                if view.is_pulsing {
                    em.destroy("timer", &view.part("pulse"))?;
                }
                if view.flight.is_on {
                    em.destroy("timer", &view.part("landed"))?;
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    /// Returns whether it was one of ours.
    pub fn destroy(&mut self, out: Out, daemon: &mut Daemon, id: &str) -> io::Result<bool> {
        let Some(place) = self.places.get(id).cloned() else {
            return Ok(false);
        };
        let name = local(id);
        let view = self.views.get_mut(&place);
        // Without the app saying which, the one after it takes its place, or else the one before.
        let next = view.and_then(|view| {
            if view.props.contains_key("active") || view.active() != name {
                return None;
            }
            let tabs = view.list();
            let at = tabs.iter().position(|t| t.name == name)?;
            let next = tabs
                .get(at + 1)
                .or(at.checked_sub(1).and_then(|b| tabs.get(b)))?;
            let next = (next.id.clone(), next.name.clone());
            view.active.clone_from(&next.1);
            Some(next.0)
        });
        // What had the focus in it is gone, too.
        let view = self.views.get_mut(&place);
        if let Some(view) = view
            && let Some((_, seat)) = view.closing.take_if(|c| c.0 == name)
        {
            focus(out, &view.part("root"), &seat)?;
        }
        self.leave(out, id)?;
        if let Some(next) = next {
            let seq = daemon.next_seq("select");
            frame(out, |em| em.event("select", seq, &next, &[]))?;
        }
        Ok(true)
    }

    /// The view that an object belongs to, and which part of it that is
    pub fn owner_of(&self, part: &str) -> Option<(String, String)> {
        let part = local(part);
        part.match_indices(MARK).find_map(|(at, _)| {
            let owner = self.prefixes.get(&part[..at])?;
            Some((owner.clone(), part[at + MARK.len()..].to_owned()))
        })
    }

    /// Say what the standard menu Window can do with each view, see `DESKTOP.md`.
    pub fn tell_actions(&mut self, out: Out) -> io::Result<()> {
        let mut all = HashMap::new();
        for (id, view) in &self.views {
            let has_several = view.tabs.len() > 1;
            let can_leave = view.is("detachable");
            let mut others = self.views.iter();
            let has_others = others
                .any(|(o, other)| is_beside((id, view), (o, other)) && !other.tabs.is_empty());
            // Each with whether there is such a thing here, and whether it can be done now
            let actions = [
                ("previous-tab", true, has_several),
                ("next-tab", true, has_several),
                ("all-tabs", true, view.size.0 > 0.0 && view.size.1 > 0.0),
                ("detach-tab", can_leave, has_several),
                ("merge-windows", can_leave, has_others),
            ];
            let list = |can: bool| {
                let some = actions
                    .iter()
                    .filter(|(_, is_there, c)| *is_there && *c == can);
                some.map(|(name, ..)| *name).collect::<Vec<_>>().join(" ")
            };
            let mut props = vec![Prop::val("for", id.clone())];
            for (name, value) in [("names", list(true)), ("disabled", list(false))] {
                if !value.is_empty() {
                    props.push(Prop::val(name, value));
                }
            }
            match view.get("window") {
                "" => {}
                window if window.contains(':') => {
                    props.push(Prop::val("window", window.to_owned()))
                }
                window => props.push(Prop::val("window", format!("{}:{window}", client(id)))),
            }
            all.insert(id.clone(), (view.part("actions"), props));
        }
        if all == self.told {
            return Ok(());
        }
        let told = std::mem::replace(&mut self.told, all);
        frame(out, |em| {
            for (id, (actions, _)) in &told {
                if !self.told.contains_key(id) {
                    em.destroy("app-actions", actions)?;
                }
            }
            let new = self
                .told
                .iter()
                .filter(|(id, new)| told.get(*id) != Some(*new));
            for (_, (actions, props)) in new {
                em.upsert("app-actions", actions, props)?;
            }
            Ok(())
        })
    }

    /// Something was chosen in the menu Window. Returns whether it is known.
    fn choose_action(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        id: &str,
        name: &str,
        seat: Option<Prop>,
    ) -> io::Result<bool> {
        match name {
            "previous-tab" => self.act(out, daemon, id, Act::Step(-1), seat),
            "next-tab" => self.act(out, daemon, id, Act::Step(1), seat),
            "all-tabs" => self.act(out, daemon, id, Act::Overview, seat),
            "detach-tab" => {
                let view = self.views.get(id).filter(|v| v.is("detachable"));
                let Some(tab) = view.and_then(|v| v.tab(v.active())) else {
                    return Ok(false);
                };
                let seq = daemon.next_seq("detach");
                frame(out, |em| em.event("detach", seq, &tab.id, seat.as_slice()))?;
                Ok(true)
            }
            // The app moves each of them, as if it had been dropped here.
            "merge-windows" => {
                let Some(view) = self.views.get(id).filter(|v| v.is("detachable")) else {
                    return Ok(false);
                };
                let others = self
                    .views
                    .iter()
                    .filter(|(o, other)| is_beside((id, view), (o, other)));
                let mut others: Vec<_> = others.collect();
                others.sort_by_key(|(id, _)| *id);
                let tabs = others.iter().flat_map(|(_, other)| other.list());
                frame(out, |em| {
                    for (tab, index) in tabs.zip(view.tabs.len()..) {
                        let mut props = vec![
                            Prop::val("tab", tab.name.clone()),
                            Prop::val("index", index.to_string()),
                        ];
                        props.extend(seat.clone());
                        em.event("attach", daemon.next_seq("attach"), id, &props)?;
                    }
                    // What was moved is in front in most apps, but nobody has asked for that here.
                    match view.tab(view.active()) {
                        Some(tab) => {
                            let seq = daemon.next_seq("select");
                            em.event("select", seq, &tab.id, seat.as_slice())
                        }
                        None => Ok(()),
                    }
                })?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// `.step tabs by=-1`, `.step tabs to=t3` and `.overview tabs`, such as from the menu of an app
    pub fn message(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        kind: &str,
        id: &str,
        props: &[Prop],
    ) -> io::Result<()> {
        let seat = seat_of(props);
        if let Some(name) = get(props, "to").filter(|_| kind == "step") {
            return self.select(out, daemon, id, local(name), seat);
        }
        let act = match kind {
            "step" => {
                let by = get(props, "by").and_then(number).unwrap_or(1.0);
                Act::Step(by.clamp(-1e6, 1e6) as i64)
            }
            _ => {
                // Without it, it closes if it is open, and opens if it isn't.
                if props.iter().any(|p| p.key() == "open") {
                    let is_open = get(props, "open") != Some("false");
                    let result = self.set_overview(out, daemon, id, is_open, seat);
                    return result.map(|_| ());
                }
                Act::Overview
            }
        };
        self.act(out, daemon, id, act, seat).map(|_| ())
    }

    fn act(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        id: &str,
        act: Act,
        seat: Option<Prop>,
    ) -> io::Result<bool> {
        let Some(view) = self.views.get(id) else {
            return Ok(false);
        };
        let tabs = view.list();
        let count = tabs.len() as i64;
        let at = tabs.iter().position(|t| t.name == view.active());
        let to = match act {
            Act::Step(by) => at.map(|at| (at as i64 + by).rem_euclid(count) as usize),
            Act::Go(at) => Some(at),
            Act::Last => tabs.len().checked_sub(1),
            Act::Overview => {
                let is_open = !view.stays_open();
                return self.set_overview(out, daemon, id, is_open, seat);
            }
            Act::Leave => {
                return match view.is_open {
                    true => self.set_overview(out, daemon, id, false, seat),
                    false => Ok(false),
                };
            }
        };
        if count < 2 {
            return Ok(false);
        }
        if let Some(name) = to.and_then(|to| tabs.get(to)).map(|t| t.name.clone()) {
            self.select(out, daemon, id, &name, seat)?;
        }
        Ok(true)
    }

    fn select(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        id: &str,
        name: &str,
        seat: Option<Prop>,
    ) -> io::Result<()> {
        if self.views.get(id).is_some_and(|v| v.is_open) {
            self.show_all(out, daemon, id, false, Some(name), seat.clone())?;
        }
        let Some(view) = self.views.get_mut(id) else {
            return Ok(());
        };
        let Some(tab) = view.tab(name).map(|t| t.id.clone()) else {
            return Ok(());
        };
        if view.active() == name {
            return Ok(());
        }
        name.clone_into(&mut view.active);
        view.closing = None;
        view.glides = true;
        // The page that has the focus can't be seen any more, so keys shouldn't get there. The app
        // hears of it afterwards, and can put the focus into the new one.
        if !view.has_focus {
            focus(out, &view.part("root"), &seat)?;
        }
        frame(out, |em| {
            // What an app says itself, it has to change itself.
            if !view.props.contains_key("active") {
                view.redraw(em)?;
                em.message("reveal", &view.part(&format!("i-{name}")), &[])?;
            }
            em.event("select", daemon.next_seq("select"), &tab, seat.as_slice())
        })
    }

    fn set_overview(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        id: &str,
        is_open: bool,
        seat: Option<Prop>,
    ) -> io::Result<bool> {
        self.show_all(out, daemon, id, is_open, None, seat)
    }

    /// Open the overview, or close it, with one of the tabs as the page or else the active one.
    fn show_all(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        id: &str,
        is_open: bool,
        name: Option<&str>,
        seat: Option<Prop>,
    ) -> io::Result<bool> {
        let Some(view) = self.views.get_mut(id) else {
            return Ok(false);
        };
        // If there is only a bar, there is nowhere to show it.
        let has_space = view.size.0 > 0.0 && view.size.1 > 0.0;
        let name = name.unwrap_or(view.active()).to_owned();
        let is_same = match is_open {
            true => view.stays_open(),
            false => !view.is_open || view.flight.whole.as_ref() == Some(&name),
        };
        if is_same || is_open && !has_space {
            return Ok(false);
        }
        view.held = None;
        // It may be on its way back.
        let (is_new, was_open) = (!view.is_open, view.stays_open());
        if is_new {
            view.query.clear();
            view.hover.clear();
            view.flight.most = view.tabs.len();
            view.flight.fresh = None;
            view.flight.scroll = view.scroll_for(&name);
            view.flight.base = view.flight.scroll;
        }
        view.is_open = true;
        view.flight.is_on = true;
        view.flight.whole = (!is_open).then(|| name.clone());
        if !view.flies(&name) {
            view.flight.tabs.push(name);
        }
        if !is_open {
            focus(out, &view.part("root"), &seat)?;
        }
        frame(out, |em| {
            match (view.is_folders, is_open) {
                (true, true) => {
                    view.settle();
                    view.redraw(em)?;
                    let to = [px("y", view.scrolled())];
                    em.message("scroll-to", &view.part("pages"), &to)?;
                }
                (true, false) => view.finish(em)?,
                _ => {
                    view.redraw(em)?;
                    view.land(em)?;
                }
            }
            // The one that it closes with has changed.
            if is_open == was_open {
                return Ok(());
            }
            let mut props = Vec::new();
            if is_open {
                em.message("focus", &view.part("find"), seat.as_slice())?;
                props.push(Prop::flag("open"));
            }
            props.extend(seat);
            em.event("overview", daemon.next_seq("overview"), id, &props)
        })?;
        Ok(true)
    }

    fn close(out: Out, daemon: &mut Daemon, tabs: &[&Tab], seat: Option<Prop>) -> io::Result<()> {
        frame(out, |em| {
            let mut tabs = tabs.iter().filter(|t| !t.is("fixed") && !t.is("pinned"));
            tabs.try_for_each(|tab| {
                em.event("close", daemon.next_seq("close"), &tab.id, seat.as_slice())
            })
        })
    }

    /// A tab goes to another place in the same view.
    fn put(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        id: &str,
        name: &str,
        to: usize,
        seat: Option<Prop>,
    ) -> io::Result<()> {
        let Some(view) = self.views.get_mut(id) else {
            return Ok(());
        };
        let ends = view.ends(name);
        let to = to.clamp(ends.0, ends.1);
        let names = view.moved(name, to);
        let is_same = view.list().iter().map(|t| &t.name).eq(names.iter());
        let order = names.join(" ");
        let tab = view.tab(name).map(|t| t.id.clone());
        view.order = names;
        view.glides = false;
        view.slides = false;
        frame(out, |em| {
            view.redraw(em)?;
            let Some(tab) = tab.filter(|_| !is_same) else {
                return Ok(());
            };
            let mut props = vec![
                Prop::val("index", to.to_string()),
                Prop::val("order", order),
            ];
            props.extend(seat);
            em.event("move", daemon.next_seq("move"), &tab, &props)
        })
    }

    fn open_menu(
        &mut self,
        out: Out,
        id: &str,
        name: &str,
        props: &[Prop],
        seat: Option<Prop>,
    ) -> io::Result<()> {
        let Some(view) = self.views.get_mut(id) else {
            return Ok(());
        };
        view.menu = Some(name.to_owned());
        let Some(tab) = view.tab(name) else {
            return Ok(());
        };
        let tabs = view.list();
        let at = tabs.iter().position(|t| t.name == name).unwrap_or(0);
        let can_close = |t: &&&Tab| !t.is("fixed") && !t.is("pinned");
        let has_others = tabs.iter().any(|t| t.name != name && can_close(&t));
        let has_after = tabs[at + 1..].iter().any(|t| can_close(&t));
        let is_pinned = tab.is("pinned");
        let after = match view.is_vertical() {
            true => tr!("Close Tabs Below"),
            false => tr!("Close Tabs to the Right"),
        };
        // Each with whether there is such a thing here, and whether it can be done
        let items = [
            ("new", tr!("New Tab"), view.is("new"), true),
            ("line1", "", view.is("new"), true),
            (
                "pin",
                if is_pinned {
                    tr!("Unpin Tab")
                } else {
                    tr!("Pin Tab")
                },
                view.is("pinnable"),
                true,
            ),
            (
                "mute",
                if tab.get("sound") == "muted" {
                    tr!("Unmute Tab")
                } else {
                    tr!("Mute Tab")
                },
                !tab.get("sound").is_empty(),
                true,
            ),
            (
                "detach",
                tr!("Move Tab to New Window"),
                view.is("detachable"),
                tabs.len() > 1,
            ),
            ("all", tr!("Show All Tabs"), view.size.1 > 0.0, true),
            ("line2", "", true, true),
            ("close", tr!("Close Tab"), true, can_close(&&tab)),
            ("others", tr!("Close Other Tabs"), true, has_others),
            ("after", after, true, has_after),
        ];
        let places = [("client-x", "x"), ("client-y", "y")].into_iter();
        let places =
            places.filter_map(|(from, to)| Some(Prop::val(to, get(props, from)?.to_owned())));
        let mut popup: Vec<Prop> = places.collect();
        popup.extend(seat);
        frame(out, |em| {
            em.upsert_with("popup", &view.part("menu"), &popup, |em| {
                for (part, label, is_there, can) in items {
                    if !is_there {
                        continue;
                    }
                    let mut props = match label {
                        "" => vec![Prop::val("type", "separator")],
                        label => vec![Prop::val("label", label)],
                    };
                    if !can {
                        props.push(Prop::flag("disabled"));
                    }
                    em.upsert("menu-item", &view.part(&format!("do-{part}")), &props)?;
                }
                Ok(())
            })
        })
    }

    /// An item of the menu was chosen.
    fn choose(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        id: &str,
        what: &str,
        seat: Option<Prop>,
    ) -> io::Result<()> {
        let Some(view) = self.views.get_mut(id) else {
            return Ok(());
        };
        let name = view.menu.clone().unwrap_or_default();
        if what == "close" && view.active() == name {
            view.closing = Some((name.clone(), seat.clone()));
        }
        let tabs = view.list();
        let Some(at) = tabs.iter().position(|t| t.name == name) else {
            return Ok(());
        };
        let tab = tabs[at];
        let mut props = Vec::new();
        match what {
            "all" => return self.set_overview(out, daemon, id, true, seat).map(|_| ()),
            "close" => return Self::close(out, daemon, &tabs[at..=at], seat),
            "after" => return Self::close(out, daemon, &tabs[at + 1..], seat),
            "others" => {
                let others: Vec<&Tab> = tabs.into_iter().filter(|t| t.name != name).collect();
                return Self::close(out, daemon, &others, seat);
            }
            "pin" => props.push(Prop::val("pinned", (!tab.is("pinned")).to_string())),
            "mute" => {
                let is_muted = tab.get("sound") == "muted";
                props.push(Prop::val("muted", (!is_muted).to_string()));
            }
            _ => {}
        }
        props.extend(seat);
        let (kind, target) = match what {
            "new" => ("new", id),
            "pin" | "mute" | "detach" => (what, tab.id.as_str()),
            _ => return Ok(()),
        };
        frame(out, |em| {
            em.event(kind, daemon.next_seq(kind), target, &props)
        })
    }

    pub fn on_event(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        kind: &str,
        (id, part): &(String, String),
        props: &[Prop],
    ) -> io::Result<Answer> {
        let seat = seat_of(props);
        if kind == "activate-action" {
            let name = get(props, "name").unwrap_or_default();
            let is_known = self.choose_action(out, daemon, id, name, seat)?;
            return Ok(is_known.into());
        }
        let Some(view) = self.views.get_mut(id) else {
            return Ok(false.into());
        };
        let (what, name) = part.split_once('-').unwrap_or((part.as_str(), ""));
        match (kind, what) {
            ("fire", "pulse") => {
                if !view.is_pulsing {
                    return Ok(true.into());
                }
                view.is_faint = !view.is_faint;
                frame(out, |em| {
                    for tab in view.tabs.iter().filter(|t| t.is("loading")) {
                        view.draw_icon(em, "", tab)?;
                    }
                    em.upsert("timer", &view.part("pulse"), &[Prop::val("delay", PULSE)])
                })?;
            }
            ("resize", "body") => {
                let side = |name| get(props, name).and_then(number).unwrap_or(0.0);
                let size = (side("width"), side("height"));
                if size != view.size {
                    view.size = size;
                    if view.is_open {
                        frame(out, |em| view.redraw_still(em))?;
                    }
                }
            }
            ("resize", "search") => {
                let height = get(props, "height").and_then(number).unwrap_or(0.0);
                if view.is_open && height > 0.0 && height != view.flight.search {
                    view.flight.search = height;
                    frame(out, |em| view.redraw_still(em))?;
                }
            }
            ("resize", "tabs") => {
                let width = get(props, "width").and_then(number).unwrap_or(0.0);
                if width != view.strip {
                    let was_there = view.has_glider();
                    view.strip = width;
                    view.glides = false;
                    frame(out, |em| {
                        // Until now, the active tab had the bubble itself.
                        if view.has_glider() != was_there {
                            let name = view.active().to_owned();
                            view.redraw_item(em, &name)?;
                        }
                        view.draw_glider(em)
                    })?;
                }
            }
            ("scroll", "pages") => {
                let place = get(props, "scroll-y").and_then(number);
                if let Some(place) = place.filter(|_| view.is_open && !view.flight.is_on) {
                    view.flight.scroll = place.max(0.0);
                    view.aim_shared(out)?;
                }
            }
            ("fire", "landed") => {
                if view.flight.whole.is_some() {
                    frame(out, |em| view.finish(em))?;
                } else if view.is_open {
                    view.settle();
                    view.flight.fresh = None;
                    frame(out, |em| view.redraw(em))?;
                }
            }
            ("pointerenter" | "pointerleave", _) => {
                match kind {
                    "pointerenter" => view.hover.insert(part.clone()),
                    _ => view.hover.remove(part),
                };
                frame(out, |em| match what {
                    "new" | "all" | "add" => view.draw_button(em, what),
                    "c" | "y" => match view.tab(name) {
                        Some(tab) => view.draw_page(em, tab, false),
                        None => Ok(()),
                    },
                    _ => view.redraw_item(em, name),
                })?;
                if what == "c" {
                    view.aim_shared(out)?;
                }
            }
            ("dragover" | "dragleave" | "drop", _) => {
                return self.on_drag(out, daemon, kind, (id.as_str(), part.as_str()), props);
            }
            ("dragend", "drag") => {
                let is_taken = get(props, "action").is_some();
                self.end_drag(out, daemon, id, is_taken)?;
            }
            ("fire", "flown") => self.on_flown(out, id)?,
            ("pointerdown", _) => {
                let button = get(props, "button").unwrap_or("0").to_owned();
                return self.on_press(out, daemon, (id.as_str(), what, name), &button, props);
            }
            ("pointermove", "i") => self.follow(out, id, props)?,
            ("pointerup" | "lostpointercapture", "i") => {
                let Some(held) = &mut view.held else {
                    return Ok(true.into());
                };
                if held.is_dragged {
                    // The rest comes with the end of the drag.
                    if kind == "pointerup" {
                        let side = |name| get(props, name).and_then(number).unwrap_or(0.0);
                        held.end = Some((side("client-x"), side("client-y")));
                    }
                    return Ok(true.into());
                }
                let held = view.held.take().expect("it is held");
                if held.is_moving {
                    // If the pointer was taken away, it goes back.
                    let to = if kind == "pointerup" {
                        held.to()
                    } else {
                        held.at
                    };
                    self.put(out, daemon, id, &held.tab, to, held.seat)?;
                }
            }
            ("input", "find") => {
                if !view.stays_open() {
                    return Ok(true.into());
                }
                view.query = get(props, "value").unwrap_or_default().to_owned();
                view.settle();
                frame(out, |em| view.redraw(em))?;
            }
            // Enter goes to the first that was found.
            ("change", "find") => {
                if view.stays_open() && props.iter().any(|p| p.key() == "entered") {
                    let tabs = view.list();
                    let found = tabs.iter().find(|t| view.is_found(t));
                    if let Some(name) = found.map(|t| t.name.clone()) {
                        self.select(out, daemon, id, &name, seat)?;
                    }
                }
            }
            ("activate", "do") => self.choose(out, daemon, id, name, seat)?,
            ("close", "menu") => {
                view.menu = None;
                frame(out, |em| em.destroy("popup", &view.part("menu")))?;
            }
            ("focus" | "blur", "tabs") => {
                view.has_focus = kind == "focus";
                view.is_directed = byo_kit::props::has(props, "directional");
                frame(out, |em| view.draw_bar(em))?;
            }
            ("keydown", _) => {
                if what == "tabs"
                    && let Some(by) = neighbor(view.is_vertical(), props)
                {
                    let tabs = view.list();
                    let at = tabs.iter().position(|t| t.name == view.active());
                    let next = at.and_then(|at| at.checked_add_signed(by));
                    let next = next.and_then(|next| tabs.get(next)).map(|t| t.name.clone());
                    if let Some(name) = next {
                        self.select(out, daemon, id, &name, seat)?;
                        return Ok(true.into());
                    }
                    // With a controller, one goes on to what is next to them.
                    return Ok((!byo_kit::props::has(props, "directional")).into());
                }
                let Some(act) = act(props) else {
                    return Ok(false.into());
                };
                return self.act(out, daemon, id, act, seat).map(Into::into);
            }
            _ => return Ok(false.into()),
        }
        Ok(true.into())
    }

    fn on_press(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        (id, what, name): (&str, &str, &str),
        button: &str,
        props: &[Prop],
    ) -> io::Result<Answer> {
        let seat = seat_of(props);
        let Some(view) = self.views.get_mut(id) else {
            return Ok(false.into());
        };
        let tab = view.tab(name);
        match (what, button) {
            // The middle button closes a tab, wherever it is pressed.
            ("i" | "x" | "s" | "c" | "y", "1") | ("x" | "y", "0") => {
                let tabs: Vec<&Tab> = tab.into_iter().collect();
                Self::close(out, daemon, &tabs, seat.clone())?;
                if view.active() == name {
                    view.closing = Some((name.to_owned(), seat));
                }
            }
            ("i" | "x" | "s" | "c" | "y", "2") => self.open_menu(out, id, name, props, seat)?,
            ("s", "0") => {
                let Some(tab) = tab else {
                    return Ok(false.into());
                };
                let is_muted = tab.get("sound") == "muted";
                let mut props = vec![Prop::val("muted", (!is_muted).to_string())];
                props.extend(seat);
                let seq = daemon.next_seq("mute");
                frame(out, |em| em.event("mute", seq, &tab.id, &props))?;
            }
            ("c", "0") => self.select(out, daemon, id, name, seat)?,
            ("new" | "add", "0") => {
                let seq = daemon.next_seq("new");
                frame(out, |em| em.event("new", seq, id, seat.as_slice()))?;
            }
            ("all", "0") => {
                self.set_overview(out, daemon, id, true, seat)?;
            }
            ("i", "0") => {
                let side = |name| get(props, name).and_then(number);
                let size = match view.is_vertical() {
                    true => "height",
                    false => "width",
                };
                // Someone takes it before it is back.
                if view.ghost.take().is_some() {
                    (view.gap, view.slides) = (None, false);
                    frame(&mut *out, |em| {
                        view.destroy_ghost(em)?;
                        view.draw_bar(em)
                    })?;
                }
                let at = view.index(name);
                let place = |x, y| (side(x).unwrap_or(0.0), side(y).unwrap_or(0.0));
                let from = place("client-x", "client-y");
                let grip = (
                    mirror::from_left(props).unwrap_or(0.0),
                    mirror::from_top(props).unwrap_or(0.0),
                );
                let card = Card {
                    grip,
                    size: mirror::size(props).unwrap_or((0.0, 0.0)),
                    at: from,
                    home: (from.0 - grip.0, from.1 - grip.1),
                    ..Card::default()
                };
                let step = side(size).filter(|s| *s > 0.0).unwrap_or(100.0) + GAP;
                view.held = at.map(|at| Held {
                    tab: name.to_owned(),
                    seat: seat.clone(),
                    from,
                    step,
                    at,
                    ends: view.ends(name),
                    by: 0.0,
                    is_moving: false,
                    is_dragged: false,
                    end: None,
                    card,
                });
                self.select(out, daemon, id, name, seat)?;
                return Ok(Answer {
                    handled: true,
                    captures: true,
                    action: None,
                });
            }
            _ => return Ok(false.into()),
        }
        Ok(true.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(props: &str) -> Option<Act> {
        let commands = byo::parser::parse(&format!("!keydown 0 x {props}")).unwrap();
        let byo::protocol::Command::Event { props, .. } = &commands[0] else {
            panic!("it is an event");
        };
        act(props)
    }

    #[test]
    fn what_keys_do() {
        for (props, wanted) in [
            ("key=Tab code=Tab mod-ctrl", Some(Act::Step(1))),
            ("key=Tab code=Tab mod-ctrl mod-shift", Some(Act::Step(-1))),
            ("key=Tab code=Tab", None),
            (
                "key='{' code=BracketLeft mod-meta mod-shift",
                Some(Act::Step(-1)),
            ),
            ("key='[' code=BracketLeft mod-meta", None),
            ("key=3 code=Digit3 mod-meta", Some(Act::Go(2))),
            ("key=9 code=Digit9 mod-ctrl", Some(Act::Last)),
            ("key=0 code=Digit0 mod-ctrl", None),
            ("key=3 code=Digit3 mod-ctrl mod-alt", None),
            ("key=3 code=Digit3", None),
            (
                "key='|' code=Backslash mod-meta mod-shift",
                Some(Act::Overview),
            ),
            ("key=Escape code=Escape", Some(Act::Leave)),
        ] {
            assert_eq!(keys(props), wanted, "{props}");
        }
    }

    #[test]
    fn others_make_space() {
        let mut held = Held {
            tab: "b".into(),
            seat: None,
            from: (0.0, 0.0),
            step: 100.0,
            at: 1,
            ends: (1, 3),
            by: 160.0,
            is_moving: true,
            is_dragged: false,
            end: None,
            card: Card::default(),
        };
        let shifts = |held: &Held| [0, 1, 2, 3].map(|at| held.shift(at));
        assert_eq!(held.to(), 3);
        assert_eq!(shifts(&held), [0.0, 160.0, -100.0, -100.0]);
        // The first one is pinned, so it stays the first.
        held.by = -300.0;
        assert_eq!(held.to(), 1);
        assert_eq!(shifts(&held), [0.0; 4]);
    }

    #[test]
    fn others_close_the_gap() {
        let shifts = |away, gap| [0, 1, 2, 3].map(|at| moved_by(at, away, gap));
        assert_eq!(shifts(Some(1), None), [0.0, 0.0, -1.0, -1.0]);
        // Over its own place, either side of it is the same.
        for gap in [1, 2] {
            assert_eq!(shifts(Some(1), Some(gap)), [0.0; 4]);
        }
        assert_eq!(shifts(Some(1), Some(0)), [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(shifts(Some(1), Some(4)), [0.0, 0.0, -1.0, -1.0]);
        // One from another window
        assert_eq!(shifts(None, Some(2)), [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(shifts(None, None), [0.0; 4]);
    }

    #[test]
    fn cards_stay_at_the_pointer() {
        let mut card = Card {
            grip: (200.0, 10.0),
            size: (240.0, 28.0),
            ..Card::default()
        };
        let look = card.look(Some((160.0, 100.0)));
        assert_eq!((look.at, look.size), ((-136.0, -10.0), (160.0, 128.0)));
        assert!(look.is_picture);
        // The pointer is on it where it was on the tab.
        assert_eq!(card.look(Some((320.0, 100.0))).at, (-200.0, -10.0));
        card.is_over = true;
        let look = card.look(Some((160.0, 100.0)));
        assert_eq!((look.at, look.size), ((-200.0, -10.0), (240.0, 28.0)));
        assert_eq!(look.seen_from((300.0, 50.0)).at, (100.0, 40.0));
    }

    #[test]
    fn pictures_fit() {
        for (width, count) in [(300.0, 1), (800.0, 3), (1600.0, 40), (0.0, 2)] {
            let (wide, high) = picture((width, 600.0), count);
            assert!((1.0..=MOST).contains(&wide), "{wide}");
            assert!(wide <= width.max(1.0) && high.is_finite());
        }
        assert_eq!(
            picture((800.0, 400.0), 3).1 * 2.0,
            picture((800.0, 400.0), 3).0
        );
    }

    #[test]
    fn places_of_pictures() {
        let size = (340.0, 170.0);
        assert_eq!(columns(800.0, 340.0), 2);
        // Two fill the row, and the third one is in the middle of the next.
        assert_eq!(place(0, 3, 800.0, size), (48.0, 24.0));
        assert_eq!(place(1, 3, 800.0, size), (412.0, 24.0));
        assert_eq!(place(2, 3, 800.0, size), (230.0, 246.0));
        // There is always one, however little space there is.
        assert_eq!(columns(0.0, 1.0), 1);
        assert!(place(0, 0, 0.0, (1.0, 0.0)).0.is_finite());
    }

    #[test]
    fn widths_of_tabs() {
        assert_eq!(tab_width(1000.0, 0, 2), WIDE);
        assert_eq!(tab_width(400.0, 1, 2), 178.0);
        assert_eq!(tab_width(400.0, 0, 9), NARROW);
    }

    #[test]
    fn groups_stay_apart() {
        let (mut tabs, mut out, mut daemon) = (Tabs::default(), Vec::new(), Daemon::new());
        let props = |all: &[(&str, &str)]| -> HashMap<String, String> {
            let all = all.iter();
            all.map(|(k, v)| ((*k).into(), (*v).into())).collect()
        };
        for (seq, (view, group)) in [("a:v", ""), ("a:w", ""), ("a:p", "private")]
            .into_iter()
            .enumerate()
        {
            let all = [("kind", "tab-view"), ("detachable", ""), ("group", group)];
            tabs.expand(&mut out, &mut daemon, seq as u64, view, props(&all))
                .unwrap();
            let tab = format!("{view}1");
            let all = [("kind", "tab"), ("in", view)];
            tabs.expand(&mut out, &mut daemon, seq as u64, &tab, props(&all))
                .unwrap();
        }
        out.clear();
        tabs.choose_action(&mut out, &mut daemon, "a:v", "merge-windows", None)
            .unwrap();
        let said = String::from_utf8(out).unwrap();
        assert!(
            said.contains("tab=w1") && !said.contains("tab=p1"),
            "{said}"
        );
        let front = said.find("!select 0 a:v1").expect(&said);
        assert!(front > said.find("!attach").unwrap(), "{said}");
    }
    #[test]
    fn many_tabs_are_drawn_once() {
        let (mut tabs, mut out, mut daemon) = (Tabs::default(), Vec::new(), Daemon::new());
        let mut expand = |id: &str, all: &[(&str, &str)]| {
            let props = all.iter().map(|(k, v)| ((*k).into(), (*v).into()));
            tabs.expand(&mut out, &mut daemon, 0, id, props.collect())
                .unwrap();
        };
        expand("a:v", &[("kind", "tab-view")]);
        for i in 0..50 {
            expand(&format!("a:t{i}"), &[("kind", "tab"), ("in", "a:v")]);
        }
        tabs.redraw_old(&mut out).unwrap();
        tabs.redraw_old(&mut out).unwrap();
        let said = String::from_utf8(out).unwrap();
        let count = |id: &str| said.matches(&format!("+view {id} ")).count();
        let first = tabs.views["a:v"].part("i-t0");
        assert_eq!(count(&first), 1, "{first}");
        assert_eq!(count(&tabs.views["a:v"].part("i-t49")), 1);
    }
}

//! `tab-view`: the documents of a window as tabs, above or next to what is in them, and all of them
//! at once as small pictures. See `TABS.md`.
//!
//! Each `tab` of the app becomes the page with what is in it. The bar with the titles is ours, made
//! of the props of the tabs. The overview has the same pages, only smaller, so it always shows them
//! as they are.

use std::collections::{HashMap, HashSet};
use std::io;

use byo::protocol::Prop;

use crate::bars::{Answer, Em, Out, frame, get};
use crate::keys;
use crate::signs::Sign;
use crate::state::{Daemon, expansion_prefix, number};
use crate::toolbar::{SOLID, bubble_skins};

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
    /// Where something would go that is dragged over it
    gap: Option<usize>,
    /// The active tab, if someone wants to close it, and who that is
    closing: Option<(String, Option<Prop>)>,
    /// The tab that there is a menu of
    menu: Option<String>,
    is_faint: bool,
    is_pulsing: bool,
    /// The bar gets the keys of someone.
    has_focus: bool,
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
        let label = tab.get("label").to_lowercase();
        let query = self.query.to_lowercase();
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
            px("translate-x", x + (wide - width) / 2.0),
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

    fn root_props(&self) -> [Prop; 2] {
        let direction = match self.is_vertical() {
            true => "flex-row",
            false => "flex-col",
        };
        let look = format!("flex {direction} {}", self.get("class"));
        [class(look), Prop::val("events", "keydown")]
    }

    /// With `has_slots`, it is for an expansion. Later, only the rest of it can be changed.
    fn draw(&self, em: &mut Em, has_slots: bool) -> io::Result<()> {
        self.draw_bar(em)?;
        let is_below = self.has_bar() && !self.is_vertical();
        let body = [
            // What makes the corners of the pictures round has the same color.
            class(match self.is_open {
                true => {
                    "relative flex-1 min-w-0 min-h-0 self-stretch flex-col bg-surface rounded-concentric"
                }
                false => "relative flex-1 min-w-0 min-h-0 self-stretch flex-col",
            }),
            Prop::val("events", "resize"),
            // The bar is what is next to the buttons of the window then.
            Prop::val(
                "safe-area",
                if is_below {
                    "0 inherit inherit"
                } else {
                    "inherit"
                },
            ),
            Prop::val(
                "safe-corners",
                if is_below {
                    "0 0 inherit inherit"
                } else {
                    "inherit"
                },
            ),
        ];
        em.upsert_with("view", &self.part("body"), &body, |em| {
            em.upsert_with("view", &self.part("pages"), &self.pages_props(), |em| {
                let grid = match self.is_open {
                    true => vec![
                        class("relative w-full shrink-0"),
                        px("height", self.extent()),
                    ],
                    false => vec![class("w-full flex-1 min-h-0 flex-col")],
                };
                em.upsert_with("view", &self.part("grid"), &grid, |em| {
                    if !has_slots {
                        return Ok(());
                    }
                    em.slot_push("_")?;
                    em.pop()
                })
            })?;
            em.upsert_with("view", &self.part("shared"), &self.shared_props(), |em| {
                if !has_slots {
                    return Ok(());
                }
                em.slot_push("content")?;
                em.pop()
            })?;
            // Pictures scroll below it, and it is above a page that gets smaller.
            let space = if is_below { "pt-1" } else { "pt-safe-offset-5" };
            let mut look = format!(
                "absolute left-0 right-0 top-0 flex-row justify-center px-6 pb-1 bg-surface \
                 rounded-concentric {space}"
            );
            if !self.is_folders {
                look += &format!(" transition-opacity duration-150 {}", self.fades());
            }
            let look = match self.is_open {
                true => look,
                false => format!("hidden {}", self.fades()),
            };
            let search = [class(look), Prop::val("events", "resize")];
            em.upsert_with("view", &self.part("search"), &search, |em| {
                if !self.is_open {
                    return Ok(());
                }
                self.draw_field(em)?;
                self.draw_button(em, "add")
            })
        })
    }

    /// Where shared content would come from. It can't be seen until then.
    fn aim_shared(&self, out: Out) -> io::Result<()> {
        if !self.is("shared") || self.is_folders || !self.stays_open() || self.flight.is_on {
            return Ok(());
        }
        frame(out, |em| {
            em.patch("view", &self.part("shared"), &self.shared_props())
        })
    }

    /// What the pages are in, which scrolls in the overview
    fn pages_props(&self) -> Vec<Prop> {
        let look = "w-full flex-1 min-h-0 flex-col";
        if !self.is_open {
            return vec![hidden(self.is("shared"), look)];
        }
        let mut props = vec![
            class(format!("{look} overflow-y-scroll")),
            Prop::val("events", "scroll"),
        ];
        // Something is on its way to a place that shouldn't move.
        if self.flight.is_on {
            props.push(px("scroll-y", self.scrolled()));
        }
        props
    }

    /// The tab whose picture the shared content comes from or goes to
    fn aim(&self) -> &str {
        let flight = &self.flight;
        let on_way = flight.whole.as_ref().or(flight.tabs.last());
        if let Some(name) = on_way.filter(|_| flight.is_on) {
            return name;
        }
        let mut hovered = self.hover.iter().filter_map(|h| h.strip_prefix("c-"));
        let hovered = hovered.next().and_then(|name| self.tab(name));
        let first = || match self.query.is_empty() {
            true => None,
            false => self.pictured().first().copied(),
        };
        hovered
            .or_else(first)
            .map_or(self.active(), |t| t.name.as_str())
    }

    /// Shared content becomes the picture of its tab, and fades then, as that is something else.
    fn shared_props(&self) -> Vec<Prop> {
        let is_shared = self.is("shared");
        if !is_shared || !self.is_open || self.is_folders {
            let is_hidden = !is_shared || self.is_open;
            return vec![hidden(is_hidden, "w-full flex-1 min-h-0 flex-col")];
        }
        let mut props = vec![
            px("left", 0.0),
            px("top", 0.0),
            px("width", self.size.0),
            px("height", self.size.1),
        ];
        let fades = match self.stays_open() {
            true => "120ms ease-out 160ms",
            false => "80ms ease-out",
        };
        props.push(match self.flight.is_on {
            true => class(match self.stays_open() {
                true => "absolute flex-col pointer-events-none opacity-0",
                false => "absolute flex-col pointer-events-none opacity-100",
            }),
            false => class("hidden opacity-0"),
        });
        if self.flight.is_on {
            let moves =
                format!("translate-x {FLIES}, translate-y {FLIES}, scale {FLIES}, opacity {fades}");
            props.push(Prop::val("transition", moves));
        }
        if self.stays_open() {
            props.extend(self.shrunk(self.aim(), self.scrolled()));
        }
        props
    }

    fn draw_field(&self, em: &mut Em) -> io::Result<()> {
        let props = [
            Prop::val("placeholder", "Search tabs"),
            Prop::val("purpose", "search"),
            Prop::val("events", "input,change"),
            class("max-w-80"),
        ];
        em.upsert("text-field", &self.part("find"), &props)
    }

    fn draw_bar(&self, em: &mut Em) -> io::Result<()> {
        let is_vertical = self.is_vertical();
        let width = number(self.get("sidebar-width")).unwrap_or(200.0);
        let look = match is_vertical {
            true => format!(
                "w-[{width}px] self-stretch shrink-0 flex-col gap-1 px-2 pb-2 pt-safe-or-2 \
                 skin-document-tab-bar skin-document-tab-bar-side"
            ),
            false => {
                // With bubbles, it goes on with the toolbar next to it, whatever that has behind it.
                let skin = if self.is_bubble() {
                    ""
                } else {
                    "skin-document-tab-bar"
                };
                // Its tabs are in the overview then. At the side, it isn't in the way.
                let fades = match (self.is_folders, self.stays_open()) {
                    (true, _) => "",
                    (_, true) => "transition-opacity duration-150 opacity-0 pointer-events-none",
                    _ => "transition-opacity duration-150 opacity-100",
                };
                format!(
                    "w-full h-safe-top-or-document-bar shrink-0 flex-row items-center gap-1 \
                     px-safe-top-or-2 {skin} {fades}"
                )
            }
        };
        let look = [hidden(!self.has_bar(), &look)];
        em.upsert_with("view", &self.part("bar"), &look, |em| {
            let look = match is_vertical {
                true => "w-full flex-1 min-h-0 flex-col gap-1 overflow-y-scroll",
                false => "flex-1 min-w-0 h-document-tab flex-row gap-1 overflow-x-scroll",
            };
            // It cuts off what is around a tab, so this is around all of them.
            let ring = match (self.has_focus, self.is_bubble()) {
                (true, true) => "rounded-full skin-focus-ring",
                (true, false) => "rounded-lg skin-focus-ring",
                _ => "",
            };
            let mut props = vec![
                class(format!("{look} {ring}")),
                Prop::val("events", "dragover,keydown,focus,blur,resize"),
            ];
            if is_vertical || !self.stays_open() {
                props.extend(keys::focusable(true));
            }
            em.upsert_with("view", &self.part("tabs"), &props, |em| {
                self.draw_glider(em)?;
                let mut tabs = self.list().into_iter().enumerate();
                tabs.try_for_each(|(at, tab)| self.draw_item(em, at, tab))
            })?;
            let look = [class("flex-row shrink-0 items-center gap-1")];
            em.upsert_with("view", &self.part("more"), &look, |em| {
                self.draw_button(em, "new")?;
                self.draw_button(em, "all")
            })
        })
    }

    /// The bubble of the active tab, which is behind all of them, and glides from one to the other
    fn draw_glider(&self, em: &mut Em) -> io::Result<()> {
        if !self.is_bubble() {
            return Ok(());
        }
        let (tabs, name) = (self.list(), self.active());
        let at = tabs.iter().position(|t| t.name == name);
        let Some(at) = at.filter(|_| self.has_glider()) else {
            return em.upsert("view", &self.part("glider"), &[class("hidden")]);
        };
        let held = self.held.as_ref().filter(|h| h.is_moving);
        let is_held = held.is_some_and(|h| h.tab == name);
        let shift = held.map_or(0.0, |h| h.shift(at));
        let time = match (held, self.glides) {
            // It is where the pointer is.
            _ if is_held => None,
            (Some(_), _) => Some("150ms ease-out"),
            (_, true) => Some(GLIDES),
            _ => None,
        };
        let skins = bubble_skins("document-tab-bubble", false, self.is(SOLID));
        let faint = match held {
            Some(h) if is_held && h.is_dragged => "opacity-30",
            _ => "",
        };
        let look = format!("absolute h-document-tab pointer-events-none {skins} {faint}");
        let is_vertical = self.is_vertical();
        let mut props = match is_vertical {
            // As far down as it is high, for each tab before it
            true => vec![
                class(format!("{look} left-0 w-full translate-y-[{}%]", at * 100)),
                px("top", at as f64 * GAP + shift),
            ],
            false => {
                let pinned = tabs.iter().filter(|t| t.is("pinned")).count();
                let others = tab_width(self.strip, pinned, tabs.len() - pinned);
                let width = |tab: &Tab| if tab.is("pinned") { PINNED } else { others };
                let before: f64 = tabs[..at].iter().map(|&t| width(t) + GAP).sum();
                vec![
                    class(format!("{look} top-0")),
                    px("left", before + shift),
                    px("width", width(tabs[at])),
                ]
            }
        };
        if let Some(time) = time {
            let moves = match is_vertical {
                true => format!("top {time}, translate-y {time}"),
                false => format!("left {time}, width {time}"),
            };
            props.push(Prop::val("transition", moves));
        }
        em.upsert("view", &self.part("glider"), &props)
    }

    /// Whether it is known where the bubble belongs. Until then, the tab has it itself.
    fn has_glider(&self) -> bool {
        self.is_bubble() && (self.is_vertical() || self.strip > 0.0)
    }

    fn draw_button(&self, em: &mut Em, part: &str) -> io::Result<()> {
        let (flag, sign) = match part {
            "new" | "add" => ("new", Sign::Plus),
            _ => ("overview", Sign::Grid),
        };
        let is_hovered = self.hover.contains(part);
        let is_bubble = self.is_bubble();
        let skins = match (is_bubble, is_hovered) {
            (true, _) => bubble_skins("bubble", false, self.is(SOLID)),
            (_, true) => "skin-document-tab-button skin-document-tab-button-hover".to_owned(),
            _ => "skin-document-tab-button".to_owned(),
        };
        // In the overview, it is at the end of the row with the search field.
        let place = match part {
            "add" => "absolute right-6 bottom-1",
            _ => "relative",
        };
        let look = format!(
            "{place} w-document-tab h-document-tab shrink-0 items-center justify-center {skins}"
        );
        let props = [
            hidden(!self.is(flag), &look),
            Prop::val("events", "pointerdown,pointerenter,pointerleave"),
        ];
        em.upsert_with("view", &self.part(part), &props, |em| {
            if is_bubble {
                let state = if is_hovered { "skin-bubble-hover" } else { "" };
                let look = format!("absolute inset-0 pointer-events-none skin-bubble-back {state}");
                em.upsert("view", &self.part(&format!("back{part}")), &[class(look)])?;
            }
            sign.draw(em, true, |name| {
                self.part(&format!("{}{name}{part}", sign.name()))
            })
        })
    }

    /// A small button in a tab. The rest of the tab stays where it is if this isn't seen. It has one
    /// of two signs.
    fn draw_small(
        &self,
        em: &mut Em,
        part: &str,
        signs: (Sign, Sign),
        is_second: bool,
        (is_there, is_seen): (bool, bool),
    ) -> io::Result<()> {
        let back = if self.hover.contains(part) {
            "skin-document-tab-sign-hover"
        } else {
            ""
        };
        let round = if self.is_bubble() { "rounded-full" } else { "" };
        let faint = if is_seen { "" } else { "opacity-0" };
        let look = format!(
            "w-5 h-5 shrink-0 items-center justify-center skin-document-tab-sign {round} {back} {faint}"
        );
        let props = [
            hidden(!is_there, &look),
            Prop::val("events", "pointerdown,pointerenter,pointerleave"),
        ];
        em.upsert_with("view", &self.part(part), &props, |em| {
            for (sign, is_it) in [(signs.0, !is_second), (signs.1, is_second)] {
                sign.draw(em, is_it, |name| {
                    self.part(&format!("{}{name}{part}", sign.name()))
                })?;
            }
            Ok(())
        })
    }

    /// The icon of a tab. `start` is that of the IDs.
    fn draw_icon(&self, em: &mut Em, start: &str, tab: &Tab) -> io::Result<()> {
        let part = |name: &str| self.part(&format!("{start}{name}-{}", tab.name));
        let (image, name) = (tab.get("image"), tab.get("icon"));
        // What is pinned has nothing else.
        let is_there = tab.is("pinned") || !image.is_empty() || !name.is_empty();
        let faint = match tab.is("loading") && self.is_faint {
            true => "opacity-30 motion-reduce:opacity-60",
            // All are as strong in the overview.
            false if start.is_empty() && self.active() != tab.name => "opacity-65",
            false => "opacity-100",
        };
        let look = format!("w-4 h-4 shrink-0 transition-opacity duration-500 {faint}");
        em.upsert_with("view", &part("k"), &[hidden(!is_there, &look)], |em| {
            let mut props = vec![hidden(image.is_empty(), "w-4 h-4 rounded-sm")];
            if !image.is_empty() {
                props.push(Prop::val("background-image", image.to_owned()));
            }
            em.upsert("view", &part("g"), &props)?;
            let name = if name.is_empty() {
                "sf:doc fd:text-x-generic"
            } else {
                name
            };
            let look = if image.is_empty() { "" } else { "hidden" };
            icon(em, &part("j"), name, "16", look)
        })
    }

    fn draw_item(&self, em: &mut Em, at: usize, tab: &Tab) -> io::Result<()> {
        let part = |name: &str| format!("{name}-{}", tab.name);
        let is_vertical = self.is_vertical();
        let is_active = self.active() == tab.name;
        let is_hovered = ["i", "x", "s"]
            .iter()
            .any(|p| self.hover.contains(&part(p)));
        let is_pinned = tab.is("pinned");
        let is_small = is_pinned && !is_vertical;
        let held = self.held.as_ref().filter(|h| h.is_moving);
        let is_held = held.is_some_and(|h| h.tab == tab.name);
        let size = match (is_vertical, is_small) {
            (true, _) => "w-full h-document-tab shrink-0 pl-side-item pr-1",
            (_, true) => "w-9 h-document-tab shrink-0 justify-center",
            _ => "flex-1 min-w-28 max-w-60 h-document-tab pl-document-tab pr-1",
        };
        let skins = match (self.is_bubble(), is_active, is_hovered) {
            (true, true, _) if !self.has_glider() => {
                bubble_skins("document-tab-bubble", false, self.is(SOLID))
            }
            (true, false, true) => {
                "skin-document-tab-bubble-item skin-document-tab-bubble-hover".to_owned()
            }
            (true, ..) => "skin-document-tab-bubble-item".to_owned(),
            (_, true, _) => "skin-document-tab skin-document-tab-selected".to_owned(),
            (_, _, true) => "skin-document-tab skin-document-tab-hover".to_owned(),
            _ => "skin-document-tab".to_owned(),
        };
        let more = match held {
            Some(h) if is_held && h.is_dragged => "opacity-30",
            // The others make space for it.
            Some(_) if !is_held => "transition-transform duration-150",
            _ => "",
        };
        let look = format!("relative flex-row items-center gap-2 {size} {skins} {more}");
        let shift = held.map_or(0.0, |h| h.shift(at));
        let events = "pointerdown,pointermove,pointerup,lostpointercapture,pointerenter,\
                      pointerleave,dragover";
        let props = [
            class(look),
            Prop::val("events", events),
            px(self.axis(), shift),
        ];
        em.upsert_with("view", &self.part(&part("i")), &props, |em| {
            self.draw_icon(em, "", tab)?;
            let look = [hidden(is_small, "flex-1 min-w-0")];
            em.upsert_with("view", &self.part(&part("b")), &look, |em| {
                let color = if is_active {
                    "text-fg"
                } else {
                    "text-fg-muted light:text-fg/75 contrast-more:text-fg"
                };
                let look = format!("text-xs truncate w-full {color}");
                text(em, &self.part(&part("n")), tab.get("label"), &look)
            })?;
            let is_muted = tab.get("sound") == "muted";
            let signs = (Sign::Playing, Sign::Muted);
            let has_sound = !tab.get("sound").is_empty() && !is_small;
            self.draw_small(em, &part("s"), signs, is_muted, (has_sound, true))?;
            // A dot says that there is something that isn't saved.
            let is_dot = tab.is("edited") && !is_hovered;
            let signs = (Sign::Cross, Sign::Dot);
            let is_seen = is_active || is_hovered || is_dot;
            let can_close = !is_pinned && !tab.is("fixed");
            self.draw_small(
                em,
                &part("x"),
                signs,
                is_dot,
                (can_close || is_dot, is_seen),
            )?;
            // Where something would go that is dragged
            let count = self.tabs.len();
            let edge = match (self.gap, is_vertical) {
                (Some(gap), false) if gap == at => "left-0 top-0.5 bottom-0.5 w-0.5",
                (Some(gap), true) if gap == at => "top-0 left-0.5 right-0.5 h-0.5",
                (Some(gap), false) if gap >= count && at + 1 == count => {
                    "right-0 top-0.5 bottom-0.5 w-0.5"
                }
                (Some(gap), true) if gap >= count && at + 1 == count => {
                    "bottom-0 left-0.5 right-0.5 h-0.5"
                }
                _ => "hidden",
            };
            let look = format!("absolute rounded-full bg-accent pointer-events-none {edge}");
            em.upsert("view", &self.part(&part("m")), &[class(look)])
        })
    }

    fn axis(&self) -> &'static str {
        match self.is_vertical() {
            true => "translate-y",
            false => "translate-x",
        }
    }

    /// The page of a tab, which is a picture of itself in the overview
    fn draw_page(&self, em: &mut Em, tab: &Tab, has_slots: bool) -> io::Result<()> {
        let part = |name: &str| self.part(&format!("{name}-{}", tab.name));
        let (wide, high) = self.picture();
        let mut cover = vec![class(format!("hidden {}", self.shown(false)))];
        let mut line = format!("hidden {}", self.shown(false));
        let mut fades = None;
        if self.is_open {
            let is_active = self.active() == tab.name;
            let is_hovered = self.hover.contains(&format!("c-{}", tab.name));
            // Not a ring, which would be behind the whole picture, too, as this has no background.
            let border = match (is_active, is_hovered) {
                (true, _) => "border-[3px] border-accent",
                (_, true) => "border-[3px] border-line-strong",
                _ => "border border-line-strong",
            };
            // A page has no frame. It comes when the picture is almost in its place.
            let is_picture = self.flight.whole.as_ref() != Some(&tab.name);
            let shown = self.shown(is_picture);
            if self.flies(&tab.name) && !self.is("shared") {
                fades = Some(Prop::val(
                    "transition",
                    match is_picture {
                        true => "opacity 120ms ease-out 160ms",
                        false => "opacity 80ms ease-out",
                    },
                ));
            }
            // Only rectangles can be cut off. So something in the color of the background is on the
            // corners, and the line above that.
            let look = format!(
                "absolute border-[{COVER}px] border-surface rounded-[{}px] pointer-events-none {shown}",
                ROUND + COVER
            );
            cover = vec![
                class(look),
                px("left", -COVER),
                px("top", -COVER),
                px("width", wide + 2.0 * COVER),
                px("height", high + 2.0 * COVER),
            ];
            line = format!(
                "absolute inset-0 rounded-[{ROUND}px] pointer-events-none {border} {shown}"
            );
        }
        cover.extend(fades.clone());
        let line: Vec<Prop> = [class(line)].into_iter().chain(fades).collect();
        let clip = self.clip_props(tab);
        let page = [class("w-full flex-1 min-h-0 flex-col")];
        em.upsert_with("view", &tab.part("root"), &self.cell_props(tab), |em| {
            em.upsert_with("view", &tab.part("around"), &self.around_props(tab), |em| {
                em.upsert_with("view", &tab.part("clip"), &clip, |em| {
                    em.upsert_with("view", &tab.part("page"), &page, |em| {
                        if !has_slots {
                            return Ok(());
                        }
                        em.slot_push("_")?;
                        em.pop()
                    })
                })?;
                em.upsert("view", &part("w"), &cover)?;
                em.upsert("view", &part("l"), &line)?;
                // What is in it can't be used while it is so small.
                let front = [
                    hidden(!self.is_open, "absolute inset-0"),
                    Prop::val("events", "pointerdown,pointerenter,pointerleave"),
                ];
                em.upsert("view", &part("c"), &front)
            })?;
            em.upsert_with("view", &part("t"), &self.title_props(tab), |em| {
                self.draw_icon(em, "o", tab)?;
                em.upsert_with("view", &part("u"), &[class("flex-1 min-w-0")], |em| {
                    let look = "text-xs truncate w-full text-fg";
                    text(em, &part("v"), tab.get("label"), look)
                })?;
                let can_close = !tab.is("fixed") && !tab.is("pinned");
                let signs = (Sign::Cross, Sign::Dot);
                self.draw_small(
                    em,
                    &format!("y-{}", tab.name),
                    signs,
                    false,
                    (can_close, true),
                )
            })
        })
    }

    /// Without a word about it if nothing moves
    fn shown(&self, is_shown: bool) -> &'static str {
        match (self.is_folders, is_shown) {
            (true, _) => "",
            (_, true) => "opacity-100",
            _ => "opacity-0",
        }
    }

    /// Whether a page is or becomes a picture together with the others, instead of coming from where all of
    /// the page was
    fn is_among_others(&self, tab: &Tab) -> bool {
        let is_whole = match self.is_open {
            true => self.flies(&tab.name),
            false => self.active() == tab.name,
        };
        !is_whole || self.is("shared")
    }

    /// A picture with its title, or the whole page. All pictures are at the top left, and moved from there, so
    /// that nothing has to be laid out again.
    fn cell_props(&self, tab: &Tab) -> Vec<Prop> {
        let is_whole = self.active() == tab.name;
        if !self.is_open {
            let shown = self.shown(!self.is_among_others(tab));
            return vec![class(match is_whole {
                true => format!("w-full flex-1 min-h-0 flex-col {shown}"),
                false => format!("hidden {shown}"),
            })];
        }
        let shown = self.shown(self.stays_open() || !self.is_among_others(tab));
        let look = match self.is_found(tab) {
            true => "absolute left-0 top-0 flex-col gap-2",
            false => "hidden",
        };
        let (x, y) = self.place(&tab.name);
        let mut props = vec![
            class(format!("{look} {shown}")),
            px("width", self.picture().0),
            px("translate-x", x),
            px("translate-y", y),
        ];
        if self.flies(&tab.name) {
            // Above the others
            props.push(Prop::val("order", "1"));
        }
        if !self.is_folders {
            let moves = match self.flight.is_on || self.flight.is_still {
                true => String::new(),
                false => format!(", translate-x {MOVES}, translate-y {MOVES}"),
            };
            let moves = format!("opacity 180ms ease-out{moves}");
            props.push(Prop::val("transition", moves));
        }
        props
    }

    /// Pictures come from a bit further down, unless they were the whole page.
    fn drift(&self, tab: &Tab) -> Vec<Prop> {
        if self.is_folders {
            return Vec::new();
        }
        let is_away = !self.is_open && self.is_among_others(tab);
        let mut props = vec![px("translate-y", if is_away { DRIFT } else { 0.0 })];
        if self.is_open {
            let moves = format!("translate-y {MOVES}, opacity 180ms ease-out");
            props.push(Prop::val("transition", moves));
        }
        props
    }

    fn around_props(&self, tab: &Tab) -> Vec<Prop> {
        let mut props = match self.is_open {
            true => vec![
                class("relative w-full shrink-0"),
                px("height", self.picture().1),
            ],
            false => vec![class("w-full flex-1 min-h-0 flex-col")],
        };
        props.extend(self.drift(tab));
        props
    }

    fn title_props(&self, tab: &Tab) -> Vec<Prop> {
        let look = "w-full h-5 shrink-0 flex-row items-center gap-1.5 px-1";
        let is_whole = self.flight.whole.as_ref() == Some(&tab.name);
        let shown = self.shown(self.is_open && !is_whole);
        let look = if self.is_open { look } else { "hidden" };
        let mut props = vec![class(format!("{look} {shown}"))];
        props.extend(self.drift(tab));
        props
    }

    /// What cuts off a page. In the overview, it always has the size of the page, and is where the overview was
    /// when it opened. From there, it is scaled around its middle.
    fn clip_props(&self, tab: &Tab) -> Vec<Prop> {
        if !self.is_open {
            return vec![class("w-full flex-1 min-h-0 flex-col")];
        }
        if self.is("shared") {
            return vec![class("absolute inset-0 flex-col overflow-clip bg-surface")];
        }
        let ((width, height), base) = (self.size, self.flight.base);
        let (x, y) = self.place(&tab.name);
        let mut props = vec![
            class("absolute flex-col overflow-clip bg-surface pointer-events-none"),
            px("width", width),
            px("height", height),
            px("left", -x),
            px("top", base - y),
        ];
        if self.flight.whole.as_ref() == Some(&tab.name) {
            props.extend([
                px("translate-x", 0.0),
                px("translate-y", self.scrolled() - base),
                Prop::val("scale", "1"),
            ]);
        } else {
            props.extend(self.shrunk(&tab.name, base));
        }
        if self.flies(&tab.name) && !self.is_folders {
            let moves = format!(
                "translate-x {FLIES}, translate-y {FLIES}, scale {FLIES}, opacity 120ms ease-out"
            );
            props.push(Prop::val("transition", moves));
        }
        // It comes out of the button for a new tab, which is at the top right. This only matters the first time.
        if self.flight.fresh.as_ref() == Some(&tab.name) && !self.is_folders {
            let x = width / 2.0 - 2.0 * BETWEEN;
            let y = self.flight.search / 2.0 + self.scrolled() - base - height / 2.0;
            props.push(Prop::val(
                "enter",
                format!("translate-x-[{x:.0}px] translate-y-[{y:.0}px] scale-[0.04] opacity-0"),
            ));
        }
        props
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
            closing: None,
            menu: None,
            is_faint: false,
            is_pulsing: false,
            has_focus: false,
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
                true => view.redraw(em),
                false => view.redraw_item(em, &name),
            }
        })?;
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
            em.destroy("view", &view.part(&format!("i-{name}")))?;
            view.pulse(em)?;
            view.redraw(em)
        })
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
            true => "Close Tabs Below",
            false => "Close Tabs to the Right",
        };
        // Each with whether there is such a thing here, and whether it can be done
        let items = [
            ("new", "New Tab", view.is("new"), true),
            ("line1", "", view.is("new"), true),
            (
                "pin",
                if is_pinned { "Unpin Tab" } else { "Pin Tab" },
                view.is("pinnable"),
                true,
            ),
            (
                "mute",
                if tab.get("sound") == "muted" {
                    "Unmute Tab"
                } else {
                    "Mute Tab"
                },
                !tab.get("sound").is_empty(),
                true,
            ),
            (
                "detach",
                "Move Tab to New Window",
                view.is("detachable"),
                tabs.len() > 1,
            ),
            ("all", "Show All Tabs", view.size.1 > 0.0, true),
            ("line2", "", true, true),
            ("close", "Close Tab", true, can_close(&&tab)),
            ("others", "Close Other Tabs", true, has_others),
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

    /// A tab that is pressed moves with the pointer.
    fn follow(&mut self, out: Out, id: &str, props: &[Prop]) -> io::Result<()> {
        let Some(view) = self.views.get_mut(id) else {
            return Ok(());
        };
        let is_vertical = view.is_vertical();
        let can_leave = view.is("detachable");
        let Some(held) = view.held.as_mut().filter(|h| !h.is_dragged) else {
            return Ok(());
        };
        let place = |name| get(props, name).and_then(number);
        let (Some(x), Some(y)) = (place("client-x"), place("client-y")) else {
            return Ok(());
        };
        let (mut along, mut across) = (x - held.from.0, y - held.from.1);
        if is_vertical {
            std::mem::swap(&mut along, &mut across);
        }
        if can_leave && across.abs() > OUT {
            held.is_moving = true;
            held.is_dragged = true;
            let tab = held.tab.clone();
            return self.drag(out, id, &tab, props);
        }
        held.by = along;
        let begins = !held.is_moving && along.abs() > FAR;
        held.is_moving |= begins;
        if !held.is_moving {
            return Ok(());
        }
        let held = view.held.as_ref().expect("it is held");
        frame(out, |em| {
            if begins {
                return view.draw_bar(em);
            }
            for (at, tab) in view.list().iter().enumerate() {
                let shift = [px(view.axis(), held.shift(at))];
                em.patch("view", &view.part(&format!("i-{}", tab.name)), &shift)?;
            }
            view.draw_glider(em)
        })
    }

    fn drag(&mut self, out: Out, id: &str, name: &str, props: &[Prop]) -> io::Result<()> {
        let Some(view) = self.views.get(id) else {
            return Ok(());
        };
        let Some(tab) = view.tab(name) else {
            return Ok(());
        };
        let mut drag = vec![
            Prop::val("types", TYPE),
            Prop::val("actions", "move"),
            // It leaves a gap that closes at the end.
            Prop::val("hold", "none"),
            Prop::val("x", "-40"),
            Prop::val("y", "-14"),
        ];
        for name in ["seat", "pointer-id"] {
            drag.extend(get(props, name).map(|v| Prop::val(name, v.to_owned())));
        }
        frame(out, |em| {
            view.draw_bar(em)?;
            em.upsert_with("drag", &view.part("drag"), &drag, |em| {
                let skin = match view.is_bubble() {
                    true => "skin-document-tab-bubble-dragged",
                    false => "skin-document-tab-dragged",
                };
                let look =
                    format!("max-w-60 h-document-tab flex-row items-center px-document-tab {skin}");
                em.upsert_with("view", &view.part("dragged"), &[class(look)], |em| {
                    let look = "text-xs truncate text-fg";
                    text(em, &view.part("called"), tab.get("label"), look)
                })
            })
        })
    }

    /// Something is dragged over a bar. Returns whether it can go there.
    fn on_drag(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        kind: &str,
        (id, part): (&str, &str),
        props: &[Prop],
    ) -> io::Result<Answer> {
        let drag = get(props, "drag").and_then(|d| self.owner_of(d));
        // It can be one of ours, and still be from another app.
        let Some((from, _)) = drag.filter(|(from, _)| client(from) == client(id)) else {
            return Ok(false.into());
        };
        let held = self
            .views
            .get(&from)
            .and_then(|v| Some((v.held.as_ref()?.tab.clone(), v.get("group").to_owned())));
        let Some((name, group)) = held else {
            return Ok(false.into());
        };
        let Some(view) = self.views.get_mut(id) else {
            return Ok(false.into());
        };
        let is_here = from == id;
        if !is_here && (!view.is("detachable") || view.get("group") != group) {
            return Ok(false.into());
        }
        let tabs = view.list();
        let below = part.strip_prefix("i-");
        let below = below.and_then(|n| tabs.iter().position(|t| t.name == n));
        let (place, size) = match view.is_vertical() {
            true => ("y", "height"),
            false => ("x", "width"),
        };
        let side = |name| get(props, name).and_then(number).unwrap_or(0.0);
        let gap = match below {
            Some(at) if side(place) > side(size) / 2.0 => at + 1,
            Some(at) => at,
            None => tabs.len(),
        };
        let is_drop = kind == "drop";
        let gap = (kind != "dragleave").then_some(gap);
        let at = tabs.iter().position(|t| t.name == name);
        let old = std::mem::replace(&mut view.gap, gap.filter(|_| !is_drop));
        if old != view.gap {
            frame(out, |em| view.draw_bar(em))?;
        }
        let Some(gap) = gap else {
            return Ok(true.into());
        };
        if is_drop {
            let seat = seat_of(props);
            match at.filter(|_| is_here) {
                // Without it, those after it are one place earlier.
                Some(at) => {
                    let to = if gap > at { gap - 1 } else { gap };
                    self.put(out, daemon, id, &name, to, seat)?;
                }
                None => {
                    let mut props =
                        vec![Prop::val("tab", name), Prop::val("index", gap.to_string())];
                    props.extend(seat);
                    let seq = daemon.next_seq("attach");
                    frame(out, |em| em.event("attach", seq, id, &props))?;
                }
            }
        }
        Ok(Answer {
            handled: true,
            captures: false,
            action: Some("move"),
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
                let held = view.held.take();
                let is_taken = get(props, "action").is_some();
                frame(out, |em| {
                    em.destroy("drag", &view.part("drag"))?;
                    view.draw_bar(em)
                })?;
                // Released where nobody wants it. With the escape key, it wasn't released.
                let Some((held, (x, y))) = held.and_then(|h| h.end.map(|end| (h, end))) else {
                    return Ok(true.into());
                };
                if let Some(tab) = view.tab(&held.tab).filter(|_| !is_taken) {
                    let mut place = vec![px("x", x), px("y", y)];
                    place.extend(held.seat);
                    let seq = daemon.next_seq("detach");
                    frame(out, |em| em.event("detach", seq, &tab.id, &place))?;
                }
            }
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
                    }
                    return Ok(true.into());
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
                let at = view.list().iter().position(|t| t.name == name);
                let step = side(size).filter(|s| *s > 0.0).unwrap_or(100.0) + GAP;
                view.held = at.map(|at| Held {
                    tab: name.to_owned(),
                    seat: seat.clone(),
                    from: (
                        side("client-x").unwrap_or(0.0),
                        side("client-y").unwrap_or(0.0),
                    ),
                    step,
                    at,
                    ends: view.ends(name),
                    by: 0.0,
                    is_moving: false,
                    is_dragged: false,
                    end: None,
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
    fn pictures_fit() {
        for (width, count) in [(300.0, 1), (800.0, 3), (1600.0, 40), (0.0, 2)] {
            let (wide, high) = picture((width, 600.0), count);
            assert!(wide >= 1.0 && wide <= MOST, "{wide}");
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
}

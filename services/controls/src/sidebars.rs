//! `navigation-view`: a sidebar next to some content, or only one of the two. People can change how wide
//! the sidebar is, and close it. If there is only space for one, it slides over the other, and can be swiped
//! away again (`slide.rs`). See “Navigation” in `CONTROLS.md`.

mod native;

use std::collections::{HashMap, HashSet};
use std::io;
use std::time::Instant;

use byo::protocol::Prop;
use byo_kit::device;
use byo_kit::mirror;
use byo_kit::motion::Point;
use byo_kit::native::Native;
use byo_kit::tr;

use crate::bars::{Answer, Em, Head, Out};
use crate::bottom::{Compact, Tabs, Target};
use crate::forms::{class, frame, text};
use crate::menus::Menus;
use crate::phone;
use crate::slide::{self, EDGE, Gestures, Look, Page, Slide, Way};
use crate::sources::Sources;
use crate::state::{Daemon, expansion_prefix, number};

use native::Parts;

/// How wide it is if nobody says it
const USUAL: f64 = 240.0;

/// From this width on, there is space for both, as in the classes with `@2xl`.
const WIDE: f64 = 672.0;

/// How long the content takes to get to its new place, in milliseconds, and after which time nobody sees
/// what is in a closed one any more
const MOVES: &str = "motion-safe:transition-all duration-200 ease-out";
const GONE: u64 = 260;

/// A page over all of it while it moves, and the soft shadow at its edge
const OVER: &str = "absolute start-0 top-0 w-full";
const SHADOW: &str = "shadow-[-4px_0_24px_rgba(0,0,0,0.18)]";

/// On both sides of the line, so that one doesn't have to hit it exactly
const GRIP: f64 = 6.0;

/// If someone makes it this much narrower than it can be, it closes.
const SHUT: f64 = 0.6;

/// Our `setting` objects, which have a number after this
const SETTING: &str = "sides_-set-";

/// Which apps should have tabs at the bottom on a phone
const TABS_SETTING: &str = "sides_-tabs";

/// What there is to see
#[derive(Clone, Copy, PartialEq)]
enum Panes {
    /// Both from 672 px, otherwise what `showing` says
    Auto,
    Both,
    Sidebar,
    Content,
}

struct Drag {
    /// Where the pointer was, and how wide it was then
    from: f64,
    width: f64,
    was_collapsed: bool,
    has_moved: bool,
}

struct Side {
    prefix: String,
    props: HashMap<String, String>,
    is_collapsed: bool,
    /// It has been closed for a while, so nothing in it may get the focus.
    is_gone: bool,
    /// The next change is one that people should see happening.
    moves: bool,
    drag: Option<Drag>,
    /// What someone has made of it
    width: Option<f64>,
    /// How wide all of it is, if that is known
    total: f64,
    /// The pages are on their way.
    slide: Option<Slide>,
    /// Someone has gone back, and the app hasn't said anything yet.
    is_ahead: bool,
    /// A finger on the screen has started at the edge.
    is_followed: bool,
    /// Nothing should move by itself.
    is_still: bool,
    /// Those at the bottom on a phone, instead of a page with the sidebar
    tabs: Option<Tabs>,
    /// There have been tabs before.
    had_tabs: bool,
    /// What of it the platform draws
    native: Parts,
    /// Which one it was that came, as those around others come first
    number: usize,
}

/// A finger on the screen that has started at the edge of these, from the outermost to the innermost, which gets it
struct Finger {
    pointer: String,
    ids: Vec<String>,
    at: Point,
}

/// The width of all with a name, which is kept in the settings
struct Saved {
    setting: String,
    width: Option<f64>,
}

#[derive(Default)]
pub struct Sidebars {
    sides: HashMap<String, Side>,
    native: Parts,
    /// By the start of the IDs of their parts
    prefixes: HashMap<String, String>,
    saved: HashMap<String, Saved>,
    gestures: Gestures,
    finger: Option<Finger>,
    is_still: bool,
    /// Someone has just gone back from a page.
    has_left: bool,
    /// What people have chosen for apps, once we have asked for it
    chosen: Option<String>,
    /// How many there have been
    count: usize,
    /// Which `!navigate` of ours an app hasn't answered yet, and the one that it is for
    asked: HashMap<u64, u64>,
    /// Someone wants to know about those without a route, and has heard about these.
    warns: bool,
    warned: HashSet<String>,
}

fn get<'a>(props: &'a [Prop], name: &str) -> Option<&'a str> {
    props.iter().find_map(|p| match p {
        Prop::Value { key, value } if key == name => Some(value.as_ref()),
        _ => None,
    })
}

fn client_of(id: &str) -> &str {
    id.split_once(':').map_or("", |(client, _)| client)
}

fn local(id: &str) -> &str {
    id.rsplit(':').next().unwrap_or(id)
}

impl Side {
    fn get(&self, name: &str) -> &str {
        self.props.get(name).map_or("", String::as_str)
    }

    fn is(&self, name: &str) -> bool {
        self.props.get(name).is_some_and(|v| v != "false")
    }

    fn part(&self, name: &str) -> String {
        format!("{}-{name}", self.prefix)
    }

    fn is_on_phone(&self) -> bool {
        phone::is_on(&self.props)
    }

    fn panes(&self) -> Panes {
        match self.get("panes") {
            "both" => Panes::Both,
            "sidebar" => Panes::Sidebar,
            "content" => Panes::Content,
            _ => Panes::Auto,
        }
    }

    /// Whether there is only space for one. As long as nobody knows how wide it is, it may be for both.
    fn is_narrow(&self) -> bool {
        match self.panes() {
            // A phone is always narrow, unless it says something else.
            Panes::Auto if self.total <= 0.0 => self.is_on_phone(),
            Panes::Auto => self.total < WIDE,
            Panes::Both => false,
            Panes::Sidebar | Panes::Content => true,
        }
    }

    fn page(&self) -> Option<Page> {
        self.is_narrow().then(|| self.shown())
    }

    /// The one that the app wants people to see if there is only space for one
    fn told(&self) -> Page {
        match self.panes() {
            Panes::Sidebar => Page::Side,
            Panes::Auto if self.get("showing") != "content" => Page::Side,
            _ => Page::Content,
        }
    }

    fn shown(&self) -> Page {
        // An app that knows what there is space for also knows what it shows, with tabs or without.
        let tabs = self.tabs.as_ref();
        match tabs.filter(|_| self.panes() == Panes::Auto) {
            Some(tabs) if tabs.shows_side() => Page::Side,
            Some(_) => Page::Content,
            None if self.is_ahead => self.first(),
            None => self.told(),
        }
    }

    /// Where people start, and get to when they go back. The other one is above it.
    fn first(&self) -> Page {
        match self.get("first") {
            "content" => Page::Content,
            _ => Page::Side,
        }
    }

    /// How much of the second page there is to see
    fn part_of(&self, page: Page) -> f64 {
        if page == self.first() { 0.0 } else { 1.0 }
    }

    fn can_go_back(&self) -> bool {
        // Tabs are next to each other, but what More has leads back to it.
        if let Some(tabs) = &self.tabs {
            return match (self.first(), self.page()) {
                (Page::Side, Some(Page::Content)) => !tabs.has_selected(),
                (Page::Content, Some(Page::Side)) => tabs.entries.selected.is_some(),
                _ => false,
            };
        }
        let can = self.props.get("can-go-back").is_none_or(|v| v != "false");
        can && self.page() == Some(self.first().other())
    }

    /// What it wants to know. It doesn't get in the way of anything if there is nothing to go back to.
    fn events(&self) -> &'static str {
        match (self.can_go_back(), self.is_followed) {
            (true, true) => {
                "resize, scroll, keydown, auxclick, pointerdown capture, pointermove capture, \
                 pointerup capture, pointercancel capture"
            }
            (true, false) => "resize, scroll, keydown, auxclick, pointerdown capture",
            (false, _) => "resize",
        }
    }

    /// There is another page than `before`. Returns whether that is something to see.
    fn turn(&mut self, before: Option<Page>) -> bool {
        let (Some(before), Some(page)) = (before, self.page()) else {
            // Nothing moves only because there is space for both now, or not any more.
            self.slide = None;
            return false;
        };
        if before == page {
            return false;
        }
        // From one tab to another, nothing moves. What was opened with More comes from the side.
        if self.tabs.as_ref().is_some_and(Tabs::has_selected) {
            self.slide = None;
            return false;
        }
        // The platform moves its own.
        if self.native.all {
            return false;
        }
        self.go(before, page, 0.0);
        true
    }

    /// Slide to a page, from where it is, or from `before`.
    fn go(&mut self, before: Page, page: Page, speed: f64) {
        let now = Instant::now();
        let from = self.slide.as_ref().map(|s| s.at(now));
        let from = from.unwrap_or(self.part_of(before));
        self.slide = Some(Slide::new(from, self.part_of(page), speed, now));
    }

    /// Someone goes back from what they have opened with More, which isn't about the app.
    fn go_inside(&mut self) -> bool {
        if self.panes() != Panes::Auto {
            return false;
        }
        let is_first = self.first() == Page::Side;
        if let Some(tabs) = &mut self.tabs {
            tabs.is_more = is_first;
        }
        self.tabs.is_some()
    }

    /// The toolbar that has the button to go back and the title instead
    fn toolbar(&self) -> Option<&str> {
        Some(self.get("toolbar")).filter(|t| !t.is_empty())
    }

    /// What the page is called that there is to see
    fn heading(&self) -> &str {
        match self.shown() {
            Page::Side => self.get("sidebar-title"),
            Page::Content => self.get("title"),
        }
    }

    /// The line at the top of the content, and the button to go back in it, if there is only space for one page
    fn bar(&self) -> (Prop, Prop) {
        let has_back = self.tabs.is_none() || self.can_go_back();
        let look = match has_back || !self.get("title").is_empty() {
            true => {
                "w-full h-safe-top-or-toolbar-sm px-safe-top-or-2 shrink-0 flex-row items-center \
                 gap-group @2xl:hidden"
            }
            // Only what covers the top of the screen
            false => "w-full h-safe-top shrink-0 overflow-clip @2xl:hidden",
        };
        (class(look), class(if has_back { "" } else { "hidden" }))
    }

    fn draw_tabs(&self, em: &mut Em) -> io::Result<()> {
        match &self.tabs {
            Some(tabs) => {
                em.patch_with(self.root_kind(), &self.part("root"), &[] as &[Prop], |em| {
                    tabs.draw(em, &self.prefix, self.native.tabs)
                })
            }
            None => Ok(()),
        }
    }

    fn is_right(&self) -> bool {
        self.get("side") == "right"
    }

    fn is_resizable(&self) -> bool {
        self.props.get("resizable").is_none_or(|v| v != "false")
    }

    fn length(&self, name: &str) -> Option<f64> {
        let value = self.props.get(name).and_then(|v| number(v));
        value.filter(|v| *v > 0.0)
    }

    fn usual(&self) -> f64 {
        self.length("sidebar-width").unwrap_or(USUAL)
    }

    /// Between which widths someone can choose
    fn limits(&self) -> (f64, f64) {
        let usual = self.usual();
        let least = self.length("min-sidebar-width").unwrap_or(usual * 0.7);
        let most = self.length("max-sidebar-width").unwrap_or(usual * 1.8);
        // The content needs some space, too.
        let most = match self.total > 0.0 {
            true => most.min((self.total * 0.6).max(usual)),
            false => most,
        };
        (least, most.max(least))
    }

    fn width(&self) -> f64 {
        let (least, most) = self.limits();
        let width = self.width.map_or(self.usual(), |w| w.clamp(least, most));
        width.round()
    }

    /// The parts that change, and what they look like
    fn looks(&self) -> Vec<(&'static str, Vec<Prop>)> {
        let panes = self.panes();
        let width = self.width();
        let now = if self.is_collapsed { 0.0 } else { width };
        let moves = if self.moves { MOVES } else { "" };
        // What is in it doesn't get narrower while it closes. It moves out of sight at its side.
        let (end, line) = match self.is_right() {
            true => ("justify-start", "border-s"),
            false => ("justify-end", "border-e"),
        };
        // The content may be what has a width, and the sidebar gets the rest.
        let rest = self.length("content-width");
        let shown = self.shown();
        let slide = self.slide.as_ref().filter(|_| self.page().is_some());
        let slides = slide.is_some();
        // One that is away is where it comes from the next time.
        let look = slide.map_or_else(
            || Look::of(self.part_of(shown), self.is_still),
            |slide| slide.look(self.is_still),
        );
        let [below_moves, above_moves, shade_moves] = look.moves.each_ref().map(slide::moves);
        let above = match panes {
            Panes::Auto => format!("{} @2xl:opacity-100", look.above),
            _ => look.above,
        };
        // Where each is, and what it has while it moves
        let below = (look.below, "bg-surface".to_owned(), below_moves);
        let above = (above, format!("bg-surface {SHADOW}"), above_moves);
        let (at_side, at_content) = match self.first() {
            Page::Side => (below, above),
            Page::Content => (above, below),
        };
        let (side_at, side_over, side_moves) = at_side;
        let (content_at, content_over, content_moves) = at_content;
        // Tabs are below the pages.
        let tall = match self.tabs {
            Some(_) => Tabs::page(),
            None => "h-full".to_owned(),
        };
        let row = format!("flex-row {tall} overflow-clip");
        let side = match (panes, shown) {
            _ if slides => format!("flex {OVER} {side_over} {side_at}"),
            (Panes::Auto, Page::Content) => {
                format!("hidden {side_at} @2xl:flex @2xl:w-[{now}px] @2xl:translate-start-0")
            }
            (Panes::Auto, Page::Side) => format!("flex w-full @2xl:w-[{now}px]"),
            (Panes::Both, _) if rest.is_some() => "flex flex-1 min-w-0".to_owned(),
            (Panes::Both, _) => format!("flex w-[{now}px]"),
            (_, Page::Side) => "flex w-full".to_owned(),
            (_, Page::Content) => format!("hidden {side_at}"),
        };
        let is_gone = self.is_collapsed && self.is_gone;
        let inner = match (panes, is_gone) {
            (Panes::Auto, false) => {
                format!("flex w-full @2xl:w-[{width}px] @2xl:{line} border-line")
            }
            (Panes::Auto, true) => "flex w-full @2xl:hidden".to_owned(),
            (Panes::Both, false) if rest.is_some() => {
                format!("flex w-full {line} border-line-faint")
            }
            (Panes::Both, false) => format!("flex w-[{width}px] {line} border-line-faint"),
            (Panes::Both, true) => "hidden".to_owned(),
            _ => "flex w-full".to_owned(),
        };
        let content = match (panes, shown) {
            _ if slides => format!("flex {OVER} {content_over} {content_at}"),
            (Panes::Auto, Page::Side) => {
                format!("hidden {content_at} @2xl:flex @2xl:flex-1 @2xl:translate-start-0")
            }
            (Panes::Both, _) => rest.map_or_else(
                || "flex flex-1".to_owned(),
                |width| format!("flex w-[{width}px] shrink-0"),
            ),
            (_, Page::Content) => "flex flex-1".to_owned(),
            (_, Page::Side) => format!("hidden {content_at}"),
        };
        let mut content = vec![
            class(format!("{content} {tall} min-w-0 flex-col")),
            content_moves,
        ];
        // The buttons of the window are over the sidebar, if it is there.
        if panes != Panes::Auto {
            let corners = match (panes, self.is_collapsed, self.is_right()) {
                (Panes::Both, false, false) => "start 0 inherit inherit inherit",
                (Panes::Both, false, true) => "start inherit 0 inherit inherit",
                _ => "inherit",
            };
            content.push(Prop::val("safe-corners", corners));
        }
        // While someone holds it, it stays, even if they have just closed the sidebar with it.
        let has_grip =
            self.is_resizable() && rest.is_none() && (!self.is_collapsed || self.drag.is_some());
        let grip = match (panes, has_grip) {
            (Panes::Auto, true) => "hidden @2xl:flex",
            (Panes::Both, true) => "flex",
            _ => "hidden",
        };
        let at = if self.is_right() { "end" } else { "start" };
        let from = width - GRIP / 2.0;
        let grip = format!("absolute top-0 {at}-[{from}px] w-[{GRIP}px] h-full {grip} {moves}");
        let (root, over) = match slides {
            true => ("overflow-clip", format!("flex {OVER} {tall}")),
            false => ("", "hidden".to_owned()),
        };
        let around = match panes {
            Panes::Auto => "@container",
            _ => "",
        };
        let own = self.get("class");
        // The first page is below the other one, so it comes first, at whichever side it is.
        let direction = match (self.first(), self.is_right()) {
            (Page::Side, false) | (Page::Content, true) => "flex-row",
            _ => "flex-row-reverse",
        };
        let mut root = format!("{around} relative flex {direction} {own} {root}");
        // Pages that move would stick out at the round corners of the window. That needs a drawing of its own, so it is
        // only there meanwhile. On a phone, apps fill the screen, or their windows do it.
        let cuts = slides && !self.is_on_phone();
        if cuts && !own.contains("rounded") {
            root += " rounded-concentric";
        }
        let cuts = match cuts {
            true => Prop::val("clip-corners", "true"),
            false => Prop::remove("clip-corners"),
        };
        vec![
            (
                "root",
                vec![class(root), Prop::val("events", self.events()), cuts],
            ),
            (
                "side",
                vec![
                    class(format!("{side} {row} shrink-0 {end} {moves}")),
                    side_moves,
                ],
            ),
            (
                "shade",
                vec![
                    class(format!("{over} bg-black/15 {}", look.shade)),
                    shade_moves,
                ],
            ),
            ("shield", vec![class(over)]),
            (
                "inner",
                vec![class(format!(
                    "{inner} h-full shrink-0 flex-col skin-sidebar"
                ))],
            ),
            ("content", content),
            ("grip", vec![class(grip)]),
        ]
    }

    fn patch(&self, em: &mut Em) -> io::Result<()> {
        let (looks, root) = match self.native.all {
            true => (self.native_looks(), "native"),
            false => (self.looks(), "view"),
        };
        looks.into_iter().try_for_each(|(part, props)| {
            let kind = if part == "root" { root } else { "view" };
            em.patch(kind, &self.part(part), &props)
        })?;
        match self.tabs {
            Some(_) => self.patch_bar(em),
            None => Ok(()),
        }
    }

    fn has_bar(&self) -> bool {
        self.panes() == Panes::Auto && self.toolbar().is_none() && !self.native.all
    }

    fn patch_bar(&self, em: &mut Em) -> io::Result<()> {
        if !self.has_bar() {
            return Ok(());
        }
        let (bar, back) = self.bar();
        em.patch("view", &self.part("bar"), &[bar])?;
        em.patch("button", &self.part("back"), &[back])
    }

    fn has_route(&self) -> bool {
        !self.is("private") && self.props.contains_key("route")
    }

    /// Where someone is, for a compositor that has an address for that. See `platforms/ROUTES.md`.
    fn route(&self, id: &str) -> Vec<Prop> {
        if !self.has_route() {
            return Vec::new();
        }
        let key = self.get("name").rsplit_once('/').map(|(_, key)| key);
        let key = key.filter(|k| !k.is_empty()).unwrap_or(local(id));
        let mut route = vec![Prop::val("route", self.get("route").to_owned())];
        if !self.get("route-part").is_empty() {
            route.push(Prop::val("route-part", self.get("route-part").to_owned()));
        }
        route.push(Prop::val("route-name", key.to_owned()));
        route
    }

    fn draw(&self, em: &mut Em, id: &str) -> io::Result<()> {
        let looks: HashMap<_, _> = match self.native.all {
            true => self.native_looks().into_iter().collect(),
            false => self.looks().into_iter().collect(),
        };
        let look = |name: &str| {
            let mut props = looks.get(name).cloned().unwrap_or_default();
            props.retain(|p| !matches!(p, Prop::Remove { .. }));
            props
        };
        let mut root = look("root");
        root.extend(self.route(id));
        em.upsert_with(self.root_kind(), &self.part("root"), &root, |em| {
            if self.native.all {
                return self.draw_native(em, look);
            }
            let is_first = self.first() == Page::Content;
            if is_first {
                self.draw_content(em, &look("content"))?;
                em.upsert("view", &self.part("shade"), &look("shade"))?;
            }
            em.upsert_with("view", &self.part("side"), &look("side"), |em| {
                em.upsert_with("view", &self.part("inner"), &look("inner"), |em| {
                    em.slot_push("sidebar")?;
                    em.pop()
                })
            })?;
            if !is_first {
                em.upsert("view", &self.part("shade"), &look("shade"))?;
                self.draw_content(em, &look("content"))?;
            }
            let mut grip = look("grip");
            grip.push(Prop::val("cursor", "col-resize"));
            let events = "pointerdown, pointermove, pointerup, dblclick";
            grip.push(Prop::val("events", events));
            em.upsert("view", &self.part("grip"), &grip)?;
            // While pages move, nothing in them scrolls or gets pressed.
            let mut shield = look("shield");
            shield.push(Prop::val("events", "scroll"));
            em.upsert("view", &self.part("shield"), &shield)?;
            match &self.tabs {
                Some(tabs) => tabs.draw(em, &self.prefix, self.native.tabs),
                None => Ok(()),
            }
        })
    }

    fn draw_content(&self, em: &mut Em, look: &[Prop]) -> io::Result<()> {
        em.upsert_with("view", &self.part("content"), look, |em| {
            if self.has_bar() {
                let (bar, back) = self.bar();
                em.upsert_with("view", &self.part("bar"), &[bar], |em| {
                    let mut props = vec![
                        Prop::val("icon", "sf:arrow.left fd:go-previous"),
                        Prop::val("label", tr!("Back")),
                        Prop::val("variant", "bubble"),
                    ];
                    props.extend(self.tabs.as_ref().map(|_| back));
                    em.upsert("button", &self.part("back"), &props)?;
                    let look = "text-sm font-semibold text-fg whitespace-nowrap";
                    text(em, &self.part("title"), self.get("title"), look)
                })?;
            }
            let rest = [
                class("w-full flex-1 min-h-0 flex-col"),
                Prop::val("safe-area", "inherit"),
            ];
            em.upsert_with("view", &self.part("rest"), &rest, |em| {
                em.slot_push("_")?;
                em.pop()
            })
        })
    }

    /// Open or close it, so that one sees where it goes.
    fn collapse(&mut self, is_collapsed: bool) {
        self.is_collapsed = is_collapsed;
        self.is_gone = false;
        self.moves = true;
    }

    /// Wait until it can't be seen any more, or don't.
    fn arm(&self, em: &mut Em) -> io::Result<()> {
        let timer = self.part("gone");
        match self.is_collapsed && !self.is_gone {
            true => em.upsert("timer", &timer, &[Prop::val("delay", GONE.to_string())]),
            false => em.destroy("timer", &timer),
        }
    }

    /// Say when the pages are where they belong, or when the app has had enough time.
    fn arm_slide(&self, em: &mut Em) -> io::Result<()> {
        let delay = match self.slide {
            Some(_) => slide::SETTLES,
            None => slide::WAITS,
        };
        let delay = Prop::val("delay", delay.to_string());
        em.upsert("timer", &self.part("slid"), &[delay])
    }
}

impl Sidebars {
    pub fn is_ours(kind: &str) -> bool {
        kind == "navigation-view"
    }

    pub fn expand(
        &mut self,
        out: Out,
        seq: u64,
        id: &str,
        props: HashMap<String, String>,
    ) -> io::Result<()> {
        if let Some(warning) = self.complaint(id, &props) {
            tracing::warn!("{warning}");
        }
        let name = props.get("name").cloned().unwrap_or_default();
        if !name.is_empty() && !self.saved.contains_key(&name) {
            let setting = format!("{SETTING}{}", self.saved.len());
            let props = [
                Prop::val("domain", "sidebars"),
                Prop::val("key", name.clone()),
                Prop::val("default", ""),
            ];
            frame(out, |em| em.upsert("setting", &setting, &props))?;
            let saved = Saved {
                setting,
                width: None,
            };
            self.saved.insert(name.clone(), saved);
        }
        let is_closed = props.get("collapsed").is_some_and(|v| v != "false");
        let is_new = !self.sides.contains_key(id);
        self.count += usize::from(is_new);
        let side = self.sides.entry(id.to_owned()).or_insert_with(|| Side {
            prefix: expansion_prefix(id),
            props: HashMap::new(),
            is_collapsed: is_closed,
            is_gone: is_closed,
            moves: false,
            drag: None,
            width: self.saved.get(&name).and_then(|s| s.width),
            total: 0.0,
            slide: None,
            is_ahead: false,
            is_followed: false,
            is_still: self.is_still,
            tabs: None,
            had_tabs: false,
            native: self.native,
            number: self.count,
        });
        // The app only decides about it when it says something new.
        let was_told = side.is("collapsed");
        let changes = !is_new && was_told != is_closed && side.is_collapsed != is_closed;
        if side.get("name") != name {
            side.width = self.saved.get(&name).and_then(|s| s.width);
        }
        let is_moved = side.is_on_phone() != phone::is_on(&props);
        let before = side.page().filter(|_| !is_new && !is_moved);
        side.props = props;
        side.native = self.native;
        // How wide it was on the monitor says nothing here, and it is narrow on any phone.
        if is_moved && side.is_on_phone() {
            side.total = 0.0;
        }
        // The app has gone back, too. Everyone can see that already.
        side.is_ahead &= side.is_narrow() && side.told() != side.first();
        let turns = side.turn(before);
        if changes {
            side.collapse(is_closed);
        }
        self.prefixes.insert(side.prefix.clone(), id.to_owned());
        let side = &self.sides[id];
        frame(out, |em| {
            let mut inside = Em::new(Vec::new());
            side.draw(&mut inside, id)?;
            em.expanded_with(seq, |em| em.raw(&inside.into_inner()))?;
            if turns {
                side.arm_slide(em)?;
            }
            match changes {
                true => side.arm(em),
                false => Ok(()),
            }
        })
    }

    /// Say which ones have no route.
    pub fn warn(&mut self) {
        self.warns = true;
    }

    /// What is wrong with one, once for each
    pub fn complaint(&mut self, id: &str, props: &HashMap<String, String>) -> Option<String> {
        let is_known = props.contains_key("route") || props.contains_key("private");
        if !self.warns || is_known || !self.warned.insert(id.to_owned()) {
            return None;
        }
        Some(format!(
            "{}: the navigation-view '{}' has neither “route” nor “private”, see platforms/ROUTES.md",
            client_of(id),
            local(id)
        ))
    }

    /// Someone wants to go somewhere else, such as back in a browser, which only the app can do. Returns whether it was asked,
    /// so that `seq` is answered once it has.
    pub fn navigate(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        seq: u64,
        id: &str,
        props: &[Prop],
    ) -> io::Result<bool> {
        let has_route = self.sides.get(id).is_some_and(Side::has_route);
        let Some(route) = get(props, "route").filter(|_| has_route) else {
            return Ok(false);
        };
        let mut place = vec![Prop::val("route", route.to_owned())];
        place.extend(get(props, "seat").map(|s| Prop::val("seat", s.to_owned())));
        let own = daemon.next_seq("navigate");
        self.asked.insert(own, seq);
        frame(out, |em| em.event("navigate", own, id, &place))?;
        Ok(true)
    }

    /// The app has answered `!navigate`, or whoever answers for one that has ended.
    pub fn answered(&mut self, out: Out, own: u64, props: &[Prop]) -> io::Result<()> {
        let Some(seq) = self.asked.remove(&own) else {
            return Ok(());
        };
        let handled = get(props, "handled") == Some("true");
        let handled = [Prop::val("handled", handled.to_string())];
        frame(out, |em| em.ack("navigate", seq, &handled))
    }

    /// The view that a part of an expansion belongs to, and which part that is
    pub fn owner_of(&self, part: &str) -> Option<(String, String)> {
        let (prefix, part) = local(part).rsplit_once('-')?;
        let owner = self.prefixes.get(prefix)?;
        let is_ours = matches!(
            part,
            "root" | "grip" | "back" | "gone" | "slid" | "shield" | "tabs"
        ) || Tabs::target(part).is_some();
        is_ours.then(|| (owner.clone(), part.to_owned()))
    }

    /// Whether any of them is on a phone
    pub fn has_phone(&self) -> bool {
        self.sides.values().any(Side::is_on_phone)
    }

    /// Whether this is one of our `setting` objects
    pub fn is_setting(id: &str) -> bool {
        local(id).starts_with(SETTING) || local(id) == TABS_SETTING
    }

    /// The settings say how wide those with a name were.
    pub fn on_setting(&mut self, out: Out, id: &str, props: &[Prop]) -> io::Result<bool> {
        if local(id) == TABS_SETTING {
            self.chosen = Some(get(props, "value").unwrap_or_default().to_owned());
            return Ok(true);
        }
        let mut all = self.saved.iter_mut();
        let Some((name, saved)) = all.find(|(_, s)| s.setting == local(id)) else {
            return Ok(false);
        };
        saved.width = get(props, "value").and_then(number);
        let (name, width) = (name.clone(), saved.width);
        self.show_width(out, &name, width)?;
        Ok(true)
    }

    /// All with this name are as wide as each other, except for one that is being changed.
    fn show_width(&mut self, out: Out, name: &str, width: Option<f64>) -> io::Result<()> {
        let all = self.sides.values_mut();
        let all = all.filter(|s| s.get("name") == name && s.width != width && s.drag.is_none());
        frame(out, |em| {
            for side in all {
                side.width = width;
                side.moves = false;
                side.patch(em)?;
            }
            Ok(())
        })
    }

    fn save(&mut self, out: Out, id: &str) -> io::Result<()> {
        let Some(side) = self.sides.get(id) else {
            return Ok(());
        };
        let (name, width) = (side.get("name").to_owned(), side.width);
        let Some(saved) = self.saved.get_mut(&name) else {
            return Ok(());
        };
        saved.width = width;
        frame(&mut *out, |em| match width {
            Some(width) => {
                let value = Prop::val("value", width.round().to_string());
                em.message("set", &saved.setting, &[value])
            }
            None => em.message("unset", &saved.setting, &[]),
        })?;
        self.show_width(out, &name, width)
    }

    /// Open it, or close it: `.toggle`, or a button that `toggles` it
    pub fn toggle(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        id: &str,
        props: &[Prop],
    ) -> io::Result<()> {
        let Some(side) = self.sides.get_mut(id) else {
            return Ok(());
        };
        side.collapse(!side.is_collapsed);
        frame(out, |em| {
            side.patch(em)?;
            side.arm(em)?;
            tell(em, daemon, id, side, props)
        })
    }

    /// Nothing should move by itself, or it may again.
    pub fn set_still(&mut self, out: Out, is_still: bool) -> io::Result<()> {
        if self.is_still == is_still {
            return Ok(());
        }
        self.is_still = is_still;
        frame(out, |em| {
            for side in self.sides.values_mut() {
                side.is_still = is_still;
                if side.page().is_some() {
                    side.patch(em)?;
                }
            }
            Ok(())
        })
    }

    /// A scroll-view has scrolled. If that was to the side, or clearly up or down, fingers aren't about pages until
    /// they are gone.
    pub fn on_scrolled(&mut self, out: Out, daemon: &mut Daemon, props: &[Prop]) -> io::Result<()> {
        let who = get(props, "seat").unwrap_or_default();
        match get(props, "phase") {
            Some("move") => self.gestures.scrolled(who, moved_by(props), Instant::now()),
            // They may have been on it when they started to swipe.
            Some("end") => {
                self.let_go(out, daemon, who, true, props)?;
            }
            _ => {}
        }
        Ok(())
    }

    /// Fingers on a touchpad are over one of ours, and nothing in it wants what they do.
    fn on_scroll(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        id: &str,
        props: &[Prop],
    ) -> io::Result<bool> {
        let who = get(props, "seat").unwrap_or_default();
        match get(props, "phase") {
            Some("move") => self.swipe(out, id, who, moved_by(props)),
            Some("end") => self.let_go(out, daemon, who, true, props),
            // A wheel, or nobody is there any more
            _ => Ok(false),
        }
    }

    /// Fingers move by `by`. Returns whether that is about the pages.
    fn swipe(&mut self, out: Out, id: &str, who: &str, by: Point) -> io::Result<bool> {
        let now = Instant::now();
        let (gesture, way) = self.gestures.add(who, by, now);
        if way != Some(Way::Back) {
            // Others around it don't have to know as long as it isn't clear.
            return Ok(way.is_none() && by.x.abs() > by.y.abs());
        }
        let id = match &gesture.holds {
            Some((held, _)) => held.clone(),
            None => id.to_owned(),
        };
        let Some(side) = self.sides.get_mut(&id) else {
            return Ok(false);
        };
        if gesture.holds.is_none() {
            if !side.can_go_back() || side.total <= 0.0 {
                return Ok(false);
            }
            let start = side.slide.as_ref().map_or(1.0, |s| s.at(now));
            gesture.holds = Some((id, start));
        } else if !side.slide.as_ref().is_some_and(|s| s.is_held) {
            // The app shows another page meanwhile.
            return Ok(true);
        }
        side.slide = Some(Slide::held(gesture.part(side.total), now));
        frame(out, |em| side.patch(em))?;
        Ok(true)
    }

    /// Fingers are gone. If `is_done` is false, something else has taken them away. Returns whether they have swiped.
    fn let_go(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        who: &str,
        is_done: bool,
        props: &[Prop],
    ) -> io::Result<bool> {
        let now = Instant::now();
        let Some(gesture) = self.gestures.end(who) else {
            return Ok(false);
        };
        let Some((id, _)) = &gesture.holds else {
            return Ok(false);
        };
        let Some(side) = self.sides.get_mut(id) else {
            return Ok(false);
        };
        if !side.slide.as_ref().is_some_and(|s| s.is_held) {
            return Ok(true);
        }
        let goes = is_done && side.can_go_back() && gesture.is_enough(side.total, now);
        let tells = goes && !side.go_inside();
        self.has_left |= goes;
        side.is_ahead = tells;
        let speed = match goes {
            true => -gesture.speed(now) / side.total.max(1.0),
            false => 0.0,
        };
        side.go(side.first().other(), side.shown(), speed);
        if side.is_still {
            side.slide = None;
        }
        frame(out, |em| {
            side.patch(em)?;
            side.draw_tabs(em)?;
            side.arm_slide(em)?;
            match tells {
                true => tell_back(em, daemon, id, props),
                false => Ok(()),
            }
        })?;
        Ok(true)
    }

    /// A finger touches the screen, which one hears of from the outside in.
    fn touch(&mut self, out: Out, id: &str, props: &[Prop]) -> io::Result<()> {
        let at = |name| get(props, name).and_then(number);
        let is_primary = get(props, "button").unwrap_or("0") == "0";
        // On a phone, it is the edge of the screen that counts, wherever the view is.
        let is_on_phone = self.sides.get(id).is_some_and(Side::is_on_phone);
        let (is_finger, x, edge) = match is_on_phone {
            true => (is_primary, device::from_edge(props), phone::EDGE),
            false => (get(props, "pointer-type") == Some("touch"), at("x"), EDGE),
        };
        let is_at_edge = x.is_some_and(|x| (0.0..edge).contains(&x));
        let pointer = get(props, "pointer-id").unwrap_or_default();
        if !is_finger || !is_at_edge {
            return Ok(());
        }
        let is_same = |f: &Finger| f.pointer == pointer && !f.ids.iter().any(|i| i == id);
        if !self.finger.as_ref().is_some_and(is_same) {
            self.forget_finger(&mut *out)?;
        }
        let finger = self.finger.get_or_insert_with(|| Finger {
            pointer: pointer.to_owned(),
            ids: Vec::new(),
            at: Point {
                x: mirror::across(props).unwrap_or(0.0),
                y: at("client-y").unwrap_or(0.0),
            },
        });
        finger.ids.push(id.to_owned());
        self.follow(out, id, true)
    }

    fn follow(&mut self, out: Out, id: &str, is_followed: bool) -> io::Result<()> {
        let Some(side) = self.sides.get_mut(id) else {
            return Ok(());
        };
        side.is_followed = is_followed;
        let events = [Prop::val("events", side.events())];
        frame(out, |em| {
            em.patch(side.root_kind(), &side.part("root"), &events)
        })
    }

    fn forget_finger(&mut self, out: Out) -> io::Result<()> {
        let ids = self.finger.take().map(|f| f.ids).unwrap_or_default();
        ids.iter()
            .try_for_each(|id| self.follow(&mut *out, id, false))
    }

    /// What a finger does that has started at the edge. Returns whether it swipes.
    fn on_finger(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        kind: &str,
        id: &str,
        props: &[Prop],
    ) -> io::Result<bool> {
        let pointer = get(props, "pointer-id").unwrap_or_default();
        let finger = self.finger.as_mut();
        let Some(finger) = finger.filter(|f| f.pointer == pointer) else {
            return Ok(false);
        };
        if finger.ids.last().is_none_or(|last| last != id) {
            return Ok(false);
        }
        let who = format!("finger {pointer}");
        if kind != "pointermove" {
            self.forget_finger(&mut *out)?;
            return self.let_go(out, daemon, &who, kind == "pointerup", props);
        }
        let at = |name| get(props, name).and_then(number);
        let at = Point {
            x: mirror::across(props).unwrap_or(finger.at.x),
            y: at("client-y").unwrap_or(finger.at.y),
        };
        let by = Point {
            x: at.x - finger.at.x,
            y: at.y - finger.at.y,
        };
        finger.at = at;
        let is_held = |s: &Self| {
            let slide = s.sides.get(id).and_then(|side| side.slide.as_ref());
            slide.is_some_and(|slide| slide.is_held)
        };
        let was_held = is_held(self);
        self.swipe(&mut *out, id, &who, by)?;
        let holds = is_held(self);
        // What it has touched first doesn't get it any more.
        if holds && !was_held {
            let root = self.sides[id].part("root");
            let pointer = [Prop::val("pointer-id", pointer.to_owned())];
            frame(out, |em| em.message("capture", &root, &pointer))?;
        }
        Ok(holds)
    }

    pub fn on_event(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        kind: &str,
        (id, part): &(String, String),
        props: &[Prop],
    ) -> io::Result<Answer> {
        let owner = (id.clone(), part.clone());
        if let Some(answer) = self.on_native(&mut *out, daemon, kind, &owner, props)? {
            return Ok(answer);
        }
        match (kind, part.as_str()) {
            ("scroll", "root") => return self.on_scroll(out, daemon, id, props).map(Into::into),
            ("scroll", "shield") => {
                self.on_scroll(out, daemon, id, props)?;
                return Ok(true.into());
            }
            ("pointerdown", "root") => {
                self.touch(out, id, props)?;
                return Ok(false.into());
            }
            ("pointermove" | "pointerup" | "pointercancel" | "lostpointercapture", "root") => {
                let is_ours = self.on_finger(out, daemon, kind, id, props)?;
                return Ok(is_ours.into());
            }
            _ => {}
        }
        let Some(side) = self.sides.get_mut(id) else {
            return Ok(false.into());
        };
        let at = || mirror::across(props).unwrap_or(0.0);
        let goes_back = match (kind, part.as_str()) {
            ("press", "back") => true,
            ("keydown", "root") => is_back(props),
            ("auxclick", "root") => get(props, "button") == Some("3"),
            _ => false,
        };
        if goes_back && side.can_go_back() {
            self.has_left = true;
            let before = side.page();
            if side.go_inside() {
                self.show_turn(out, id, before)?;
                return Ok(true.into());
            }
        }
        match (kind, part.as_str()) {
            ("press", "back") => frame(out, |em| tell_back(em, daemon, id, props))?,
            ("keydown", "root") if side.can_go_back() && is_back(props) => {
                frame(out, |em| tell_back(em, daemon, id, props))?;
            }
            // The button at the side of a mouse
            ("auxclick", "root") if side.can_go_back() && get(props, "button") == Some("3") => {
                frame(out, |em| tell_back(em, daemon, id, props))?;
            }
            ("resize", "root") => {
                let before = (side.width(), side.page());
                side.total = get(props, "width").and_then(number).unwrap_or(0.0);
                if side.page().is_some() != before.1.is_some() {
                    side.slide = None;
                    side.is_ahead = false;
                }
                if (side.width(), side.page()) != before {
                    side.moves = false;
                    frame(out, |em| side.patch(em))?;
                }
            }
            ("fire", "slid") => {
                let Some(slide) = side.slide.take() else {
                    // The app didn't go back.
                    if std::mem::take(&mut side.is_ahead) {
                        side.turn(Some(side.first()));
                        frame(out, |em| {
                            side.patch(em)?;
                            side.arm_slide(em)
                        })?;
                    }
                    return Ok(true.into());
                };
                // Someone has caught it before it was there.
                if slide.is_held {
                    side.slide = Some(slide);
                    return Ok(true.into());
                }
                frame(out, |em| {
                    side.patch(em)?;
                    match side.is_ahead {
                        true => side.arm_slide(em),
                        false => Ok(()),
                    }
                })?;
            }
            ("fire", "gone") => {
                side.is_gone = side.is_collapsed;
                side.moves = false;
                frame(out, |em| side.patch(em))?;
            }
            ("pointerdown", "grip") if get(props, "button").unwrap_or("0") == "0" => {
                side.drag = Some(Drag {
                    from: at(),
                    width: side.width(),
                    was_collapsed: side.is_collapsed,
                    has_moved: false,
                });
                return Ok(Answer {
                    handled: true,
                    captures: true,
                    action: None,
                });
            }
            ("pointermove", "grip") => {
                let Some(drag) = &mut side.drag else {
                    return Ok(false.into());
                };
                let by = at() - drag.from;
                // A press alone changes nothing.
                if by == 0.0 && !drag.has_moved {
                    return Ok(true.into());
                }
                drag.has_moved = true;
                let is_right = side.props.get("side").is_some_and(|s| s == "right");
                let wanted = drag.width + if is_right { -by } else { by };
                let (least, most) = side.limits();
                let is_shut = side.is("collapsible") && wanted < least * SHUT;
                let is_other = is_shut != side.is_collapsed;
                match is_other {
                    true => side.collapse(is_shut),
                    false => side.moves = false,
                }
                if !is_shut {
                    side.width = Some(wanted.clamp(least, most).round());
                }
                frame(out, |em| {
                    side.patch(em)?;
                    if is_other { side.arm(em) } else { Ok(()) }
                })?;
            }
            ("pointerup" | "lostpointercapture", "grip") => {
                let Some(drag) = side.drag.take() else {
                    return Ok(false.into());
                };
                if side.is_collapsed != drag.was_collapsed {
                    // It opens again as it was.
                    side.width = Some(drag.width);
                    frame(&mut *out, |em| tell(em, daemon, id, side, props))?;
                } else if drag.has_moved {
                    self.save(out, id)?;
                }
            }
            ("dblclick", "grip") => {
                side.drag = None;
                side.width = None;
                side.moves = true;
                frame(&mut *out, |em| side.patch(em))?;
                self.save(out, id)?;
            }
            _ => return Ok(false.into()),
        }
        Ok(true.into())
    }

    /// Another page is there, which people should see happening.
    fn show_turn(&mut self, out: Out, id: &str, before: Option<Page>) -> io::Result<()> {
        let Some(side) = self.sides.get_mut(id) else {
            return Ok(());
        };
        let turns = side.turn(before);
        frame(out, |em| {
            side.patch(em)?;
            side.draw_tabs(em)?;
            match turns {
                true => side.arm_slide(em),
                false => Ok(()),
            }
        })
    }

    /// Whether someone has gone back from a page since the last time
    pub fn take_left(&mut self) -> bool {
        std::mem::take(&mut self.has_left)
    }

    /// The tab that a part is, if it is one: the view, its list, and the entry
    pub fn tab_of(
        &self,
        kind: &str,
        (id, part): &(String, String),
        props: &[Prop],
    ) -> Option<(&str, Target)> {
        let tabs = self.sides.get(id)?.tabs.as_ref()?;
        let target = match (kind, part.as_str()) {
            ("click", part) => Tabs::target(part),
            ("change", "tabs") => get(props, "value").and_then(Tabs::chosen_in),
            _ => None,
        };
        Some((&tabs.entries.list, target?))
    }

    /// The tab More was pressed, which shows the sidebar as a page.
    pub fn show_more(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        id: &str,
        props: &[Prop],
    ) -> io::Result<()> {
        let side = self.sides.get_mut(id);
        if let Some(side) = side.as_ref().filter(|s| s.panes() != Panes::Auto) {
            // Only the app can do that then.
            return match side.shown() {
                Page::Side => Ok(()),
                Page::Content => frame(out, |em| tell_back(em, daemon, id, props)),
            };
        }
        let before = side.as_ref().and_then(|s| s.page());
        if let Some(tabs) = side.and_then(|s| s.tabs.as_mut()) {
            tabs.is_more = true;
        }
        self.show_turn(out, id, before)
    }

    fn compact(&self, id: &str, side: &Side, menus: &Menus) -> Compact {
        let client = client_of(id);
        // Apps can have a name for each of theirs, as in `org.byo.Notes/list`.
        let name = side.get("name").split('/').next().unwrap_or_default();
        let app = menus.app_id(client).unwrap_or(name);
        let chosen = self.chosen.as_deref().unwrap_or_default();
        let chosen = Compact::chosen(chosen, &[client, name, app]);
        let own = || Compact::parse(side.get("compact"));
        chosen.or_else(own).unwrap_or_default()
    }

    /// The one that this is directly in
    fn around(&self, side: &Side) -> Option<(&str, &Side)> {
        let (id, around) = self.sides.get_key_value(side.get("in"))?;
        Some((id, around))
    }

    /// Whether a list could be the one of this. Of several in each other, only one has it.
    fn may_have_list(&self, id: &str, side: &Side) -> bool {
        let is_candidate = |id: &str, side: &Side| {
            let is_in_side = side.get("inside") == "sidebar";
            let mut others = self.sides.values();
            let has_other = others.any(|s| s.get("inside") == "sidebar" && s.get("in") == id);
            !has_other && (is_in_side || self.around(side).is_none())
        };
        let is_before = |(other, s): (&String, &Side)| {
            client_of(other) == client_of(id) && s.number < side.number && is_candidate(other, s)
        };
        is_candidate(id, side) && !self.sides.iter().any(is_before)
    }

    /// Whether there is space for something on the page that it is on
    fn is_seen(&self, side: &Side) -> bool {
        // Nothing is that deep, but IDs could be wrong.
        let mut side = side;
        for _ in 0..8 {
            let Some((_, around)) = self.around(side) else {
                return true;
            };
            let page = match side.get("inside") {
                "sidebar" => Page::Side,
                _ => Page::Content,
            };
            if around.page().is_some_and(|shown| shown != page) {
                return false;
            }
            side = around;
        }
        true
    }

    /// Those that there is only space for one page of
    pub fn paged(&self) -> HashSet<String> {
        let paged = self.sides.iter().filter(|(_, side)| side.page().is_some());
        paged.map(|(id, _)| id.clone()).collect()
    }

    /// What toolbars have at their start, for those that say which one it is. Of several in each other, the innermost
    /// that has something counts.
    pub fn heads(&self) -> HashMap<String, Head> {
        let mut heads: HashMap<String, Head> = HashMap::new();
        let is_it = |s: &&(&String, &Side)| s.1.page().is_some() && self.is_seen(s.1);
        let mut sides: Vec<(&String, &Side)> = self.sides.iter().collect();
        sides.retain(|s| is_it(&s));
        sides.sort_unstable_by_key(|(_, side)| side.number);
        for (id, side) in sides {
            let Some(toolbar) = side.toolbar() else {
                continue;
            };
            let head = heads
                .entry(format!("{}:{toolbar}", client_of(id)))
                .or_default();
            if side.can_go_back() {
                head.back = Some(id.clone());
            }
            if !side.heading().is_empty() {
                side.heading().clone_into(&mut head.title);
            }
        }
        heads
    }

    /// Lists or anything else may have changed, so there may be other tabs now. Returns what has to be chosen, as its
    /// list and place, so that an app shows what the first tab stands for.
    pub fn update_tabs(
        &mut self,
        out: Out,
        sources: &mut Sources,
        menus: &Menus,
    ) -> io::Result<Vec<(String, usize)>> {
        let chosen = sources.take_chosen();
        let mut starts = Vec::new();
        if !self.has_phone() && self.sides.values().all(|s| s.tabs.is_none()) {
            sources.set_alone(out, HashSet::new())?;
            return Ok(starts);
        }
        if self.chosen.is_none() && !self.sides.is_empty() {
            self.chosen = Some(String::new());
            let props = [
                Prop::val("domain", "sidebars"),
                Prop::val("key", "navigation-tabs"),
                Prop::val("default", ""),
            ];
            frame(&mut *out, |em| em.upsert("setting", TABS_SETTING, &props))?;
        }
        let mut changed = Vec::new();
        let mut alone = HashSet::new();
        for (id, side) in &self.sides {
            let name = side.props.get("tabs").map(String::as_str);
            let can = side.is_on_phone() && side.is_narrow();
            let can = can && (name.is_some() || self.may_have_list(id, side));
            let list = sources.list_of(id, name).filter(|_| can);
            alone.extend(list.map(str::to_owned));
            let entries = list.and_then(|list| sources.entries(list));
            let mut tabs = entries.and_then(|e| Tabs::new(e, self.compact(id, side, menus)));
            match (&mut tabs, &side.tabs) {
                (Some(tabs), _) if side.panes() != Panes::Auto => {
                    tabs.is_more = side.shown() == Page::Side;
                }
                (Some(tabs), Some(old)) => {
                    let is_chosen = chosen.as_ref() == Some(&tabs.entries.list);
                    tabs.is_more = old.is_more && !is_chosen;
                }
                _ => {}
            }
            if tabs != side.tabs {
                changed.push((id.clone(), tabs));
            }
        }
        sources.set_alone(&mut *out, alone)?;
        for (id, tabs) in changed {
            let Some(side) = self.sides.get_mut(&id) else {
                continue;
            };
            let is_same_look = side.tabs.is_some() == tabs.is_some();
            let before = side.page().filter(|_| is_same_look);
            side.tabs = tabs;
            // An app that says what it shows may have started with the sidebar, as without tabs.
            if let Some(tabs) = side.tabs.as_ref().filter(|_| !side.had_tabs) {
                side.had_tabs = true;
                let is_away = side.panes() != Panes::Auto && tabs.is_more && tabs.has_selected();
                let start = tabs.entries.selected.filter(|_| is_away);
                starts.extend(start.map(|at| (tabs.entries.list.clone(), at)));
            }
            side.is_ahead = false;
            if side.tabs.is_none() {
                side.slide = None;
                frame(&mut *out, |em| {
                    em.destroy(Tabs::kind(side.native.tabs), &side.part("tabs"))?;
                    side.patch_bar(em)
                })?;
            }
            self.show_turn(&mut *out, &id, before)?;
        }
        Ok(starts)
    }

    /// Returns whether it was one of ours.
    pub fn destroy(&mut self, out: Out, id: &str) -> io::Result<bool> {
        let Some(side) = self.sides.remove(id) else {
            return Ok(false);
        };
        self.prefixes.remove(&side.prefix);
        self.gestures.forget(id);
        if side.slide.is_some() || side.is_ahead {
            frame(&mut *out, |em| em.destroy("timer", &side.part("slid")))?;
        }
        if side.is_collapsed && !side.is_gone {
            frame(out, |em| em.destroy("timer", &side.part("gone")))?;
        }
        Ok(true)
    }
}

/// How far fingers on a touchpad have moved something
fn moved_by(props: &[Prop]) -> Point {
    let delta = |name| get(props, name).and_then(number).unwrap_or(0.0);
    Point {
        x: delta("delta-x"),
        y: delta("delta-y"),
    }
}

/// Whether a key goes back, as in a browser
fn is_back(props: &[Prop]) -> bool {
    let is = |name: &str| props.iter().any(|p| p.key() == name);
    match get(props, "key") {
        Some("[") => (is("mod-ctrl") || is("mod-meta")) && !is("mod-alt") && !is("mod-shift"),
        Some("BrowserBack") => true,
        _ => false,
    }
}

fn tell_back(em: &mut Em, daemon: &mut Daemon, id: &str, props: &[Prop]) -> io::Result<()> {
    let seat = get(props, "seat").map(|s| Prop::val("seat", s.to_owned()));
    em.event("back", daemon.next_seq("back"), id, seat.as_slice())
}

/// Tell the app that someone has opened or closed it.
fn tell(em: &mut Em, daemon: &mut Daemon, id: &str, side: &Side, props: &[Prop]) -> io::Result<()> {
    let mut change = vec![Prop::val("collapsed", side.is_collapsed.to_string())];
    change.extend(get(props, "seat").map(|s| Prop::val("seat", s.to_owned())));
    em.event("change", daemon.next_seq("change"), id, &change)
}

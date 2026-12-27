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

/// In the IDs of all parts, to tell them from those of others
const MARK: &str = "-tv-";

/// How far the pointer moves until a tab does, and until it leaves the bar
const FAR: f64 = 4.0;
const OUT: f64 = 32.0;

/// Between two tabs, as in the classes
const GAP: f64 = 4.0;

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
}

#[derive(Default)]
pub struct Tabs {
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
        has && !self.is_open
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
            let look = "w-full shrink-0 flex-row justify-center px-6 pt-safe-offset-5";
            let look = [hidden(!self.is_open, look)];
            em.upsert_with("view", &self.part("search"), &look, |em| {
                match self.is_open {
                    true => self.draw_field(em),
                    false => Ok(()),
                }
            })?;
            let look = match self.is_open {
                true => "w-full flex-1 min-h-0 flex-col overflow-y-scroll",
                false => "w-full flex-1 min-h-0 flex-col",
            };
            let is_hidden = self.is("shared") && !self.is_open;
            let look = [hidden(is_hidden, look)];
            em.upsert_with("view", &self.part("pages"), &look, |em| {
                let look = match self.is_open {
                    true => "w-full shrink-0 flex-row flex-wrap justify-center gap-6 p-6",
                    false => "w-full flex-1 min-h-0 flex-col",
                };
                em.upsert_with("view", &self.part("grid"), &[class(look)], |em| {
                    if !has_slots {
                        return Ok(());
                    }
                    em.slot_push("_")?;
                    em.pop()
                })
            })?;
            let is_hidden = !self.is("shared") || self.is_open;
            let look = [hidden(is_hidden, "w-full flex-1 min-h-0 flex-col")];
            em.upsert_with("view", &self.part("shared"), &look, |em| {
                if !has_slots {
                    return Ok(());
                }
                em.slot_push("content")?;
                em.pop()
            })
        })
    }

    fn draw_field(&self, em: &mut Em) -> io::Result<()> {
        let props = [
            Prop::val("placeholder", "Search tabs"),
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
            false => "w-full h-safe-top-or-document-bar shrink-0 flex-row items-center gap-1 \
                      px-safe-top-or-2 skin-document-tab-bar"
                .to_owned(),
        };
        let look = [hidden(!self.has_bar(), &look)];
        em.upsert_with("view", &self.part("bar"), &look, |em| {
            let look = match is_vertical {
                true => "w-full flex-1 min-h-0 flex-col gap-1 overflow-y-scroll",
                false => "flex-1 min-w-0 h-document-tab flex-row gap-1 overflow-x-scroll",
            };
            // It cuts off what is around a tab, so this is around all of them.
            let ring = match self.has_focus {
                true => "rounded-lg skin-focus-ring",
                false => "",
            };
            let mut props = vec![
                class(format!("{look} {ring}")),
                Prop::val("events", "dragover,keydown,focus,blur"),
            ];
            props.extend(keys::focusable(true));
            em.upsert_with("view", &self.part("tabs"), &props, |em| {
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

    fn draw_button(&self, em: &mut Em, part: &str) -> io::Result<()> {
        let (flag, sign) = match part {
            "new" => ("new", Sign::Plus),
            _ => ("overview", Sign::Grid),
        };
        let back = if self.hover.contains(part) {
            "skin-document-tab-button-hover"
        } else {
            ""
        };
        let look = format!(
            "w-document-tab h-document-tab shrink-0 items-center justify-center skin-document-tab-button {back}"
        );
        let props = [
            hidden(!self.is(flag), &look),
            Prop::val("events", "pointerdown,pointerenter,pointerleave"),
        ];
        em.upsert_with("view", &self.part(part), &props, |em| {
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
        let faint = if is_seen { "" } else { "opacity-0" };
        let look = format!(
            "w-5 h-5 shrink-0 items-center justify-center skin-document-tab-sign {back} {faint}"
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
        let back = match (is_active, is_hovered) {
            (true, _) => "skin-document-tab-selected",
            (_, true) => "skin-document-tab-hover",
            _ => "",
        };
        let more = match held {
            Some(h) if is_held && h.is_dragged => "opacity-30",
            // The others make space for it.
            Some(_) if !is_held => "transition-transform duration-150",
            _ => "",
        };
        let look =
            format!("relative flex-row items-center gap-2 {size} skin-document-tab {back} {more}");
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
        let is_active = self.active() == tab.name;
        let part = |name: &str| self.part(&format!("{name}-{}", tab.name));
        let (wide, high) = picture(self.size, self.tabs.len());
        let whole = "w-full flex-1 min-h-0 flex-col";
        let mut root = vec![match self.is_open {
            true => hidden(!self.is_found(tab), "shrink-0 flex-col gap-2"),
            false => hidden(!is_active, whole),
        }];
        let mut around = vec![class(whole)];
        let mut clip = whole;
        let mut page = vec![class(whole)];
        let mut cover = vec![class("hidden")];
        let mut line = "hidden".to_owned();
        if self.is_open {
            root.push(px("width", wide));
            let is_hovered = self.hover.contains(&format!("c-{}", tab.name));
            // Not a ring, which would be behind the whole picture, too, as this has no background.
            let border = match (is_active, is_hovered) {
                (true, _) => "border-[3px] border-accent",
                (_, true) => "border-[3px] border-line-strong",
                _ => "border border-line-strong",
            };
            around = vec![class("relative w-full shrink-0"), px("height", high)];
            // Only rectangles can be cut off. So something in the color of the background is on the
            // corners, and the line above that.
            clip = "absolute inset-0 flex-col overflow-clip bg-surface";
            let look = format!(
                "absolute border-[{COVER}px] border-surface rounded-[{}px] pointer-events-none",
                ROUND + COVER
            );
            cover = vec![
                class(look),
                px("left", -COVER),
                px("top", -COVER),
                px("width", wide + 2.0 * COVER),
                px("height", high + 2.0 * COVER),
            ];
            line = format!("absolute inset-0 rounded-[{ROUND}px] pointer-events-none {border}");
            if !self.is("shared") {
                // It has the size that it always has, and is scaled around its middle.
                let (width, height) = self.size;
                page = vec![
                    class("absolute flex-col"),
                    px("width", width),
                    px("height", height),
                    px("left", (wide - width) / 2.0),
                    px("top", (high - height) / 2.0),
                    Prop::val("scale", format!("{:.4}", wide / width.max(1.0))),
                ];
            }
        }
        em.upsert_with("view", &tab.part("root"), &root, |em| {
            em.upsert_with("view", &tab.part("around"), &around, |em| {
                em.upsert_with("view", &tab.part("clip"), &[class(clip)], |em| {
                    em.upsert_with("view", &tab.part("page"), &page, |em| {
                        if !has_slots {
                            return Ok(());
                        }
                        em.slot_push("_")?;
                        em.pop()
                    })
                })?;
                em.upsert("view", &part("w"), &cover)?;
                em.upsert("view", &part("l"), &[class(line)])?;
                // What is in it can't be used while it is so small.
                let front = [
                    hidden(!self.is_open, "absolute inset-0"),
                    Prop::val("events", "pointerdown,pointerenter,pointerleave"),
                ];
                em.upsert("view", &part("c"), &front)
            })?;
            let look = "w-full h-5 shrink-0 flex-row items-center gap-1.5 px-1";
            em.upsert_with("view", &part("t"), &[hidden(!self.is_open, look)], |em| {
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

    pub fn expand(
        &mut self,
        out: Out,
        seq: u64,
        id: &str,
        props: HashMap<String, String>,
    ) -> io::Result<()> {
        if props.get("kind").is_some_and(|k| k == "tab") {
            return self.expand_tab(out, seq, id, props);
        }
        let prefix = expansion_prefix(id);
        self.prefixes.insert(prefix.clone(), id.to_owned());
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
        });
        let before = view.active().to_owned();
        view.props = props;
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
        })
    }

    fn expand_tab(
        &mut self,
        out: Out,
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
                true
            }
        };
        frame(out, |em| {
            if let Some(tab) = view.tab(&name) {
                em.expanded_with(seq, |em| view.draw_page(em, tab, true))?;
            }
            view.pulse(em)?;
            match is_other {
                true => view.redraw(em),
                false => view.redraw_item(em, &name),
            }
        })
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
            _ => Act::Overview,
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
                let is_open = !view.is_open;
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
            self.set_overview(out, daemon, id, false, seat.clone())?;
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
        let Some(view) = self.views.get_mut(id) else {
            return Ok(false);
        };
        // If there is only a bar, there is nowhere to show it.
        let has_space = view.size.0 > 0.0 && view.size.1 > 0.0;
        if view.is_open == is_open || is_open && !has_space {
            return Ok(false);
        }
        view.is_open = is_open;
        view.query.clear();
        view.hover.clear();
        view.held = None;
        if !is_open {
            focus(out, &view.part("root"), &seat)?;
        }
        frame(out, |em| {
            if !is_open {
                em.destroy("text-field", &view.part("find"))?;
            }
            view.redraw(em)?;
            if is_open {
                em.message("focus", &view.part("find"), seat.as_slice())?;
            }
            let mut props: Vec<Prop> = is_open.then(|| Prop::flag("open")).into_iter().collect();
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
            true => "Close tabs below",
            false => "Close tabs to the right",
        };
        // Each with whether there is such a thing here, and whether it can be done
        let items = [
            ("new", "New tab", view.is("new"), true),
            ("line1", "", view.is("new"), true),
            (
                "pin",
                if is_pinned { "Unpin tab" } else { "Pin tab" },
                view.is("pinnable"),
                true,
            ),
            (
                "mute",
                if tab.get("sound") == "muted" {
                    "Unmute tab"
                } else {
                    "Mute tab"
                },
                !tab.get("sound").is_empty(),
                true,
            ),
            (
                "detach",
                "Move tab to new window",
                view.is("detachable"),
                tabs.len() > 1,
            ),
            ("all", "Show all tabs", view.size.1 > 0.0, true),
            ("line2", "", true, true),
            ("close", "Close tab", true, can_close(&&tab)),
            ("others", "Close other tabs", true, has_others),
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
            Ok(())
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
            Prop::val("x", "-40"),
            Prop::val("y", "-14"),
        ];
        for name in ["seat", "pointer-id"] {
            drag.extend(get(props, name).map(|v| Prop::val(name, v.to_owned())));
        }
        frame(out, |em| {
            view.draw_bar(em)?;
            em.upsert_with("drag", &view.part("drag"), &drag, |em| {
                let look = "max-w-60 h-document-tab flex-row items-center px-document-tab \
                            skin-document-tab-dragged";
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
                        frame(out, |em| view.redraw(em))?;
                    }
                }
            }
            ("pointerenter" | "pointerleave", _) => {
                match kind {
                    "pointerenter" => view.hover.insert(part.clone()),
                    _ => view.hover.remove(part),
                };
                frame(out, |em| match what {
                    "new" | "all" => view.draw_button(em, what),
                    "c" | "y" => match view.tab(name) {
                        Some(tab) => view.draw_page(em, tab, false),
                        None => Ok(()),
                    },
                    _ => view.redraw_item(em, name),
                })?;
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
                view.query = get(props, "value").unwrap_or_default().to_owned();
                frame(out, |em| {
                    let mut tabs = view.tabs.iter();
                    tabs.try_for_each(|tab| view.draw_page(em, tab, false))
                })?;
            }
            // Enter goes to the first that was found.
            ("change", "find") => {
                if view.is_open && props.iter().any(|p| p.key() == "entered") {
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
            ("new", "0") => {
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
            tabs.expand(&mut out, seq as u64, view, props(&all))
                .unwrap();
            let tab = format!("{view}1");
            let all = [("kind", "tab"), ("in", view)];
            tabs.expand(&mut out, seq as u64, &tab, props(&all))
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

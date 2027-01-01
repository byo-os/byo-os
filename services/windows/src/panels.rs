//! Small panels next to something, such as what a word means: `floating-panel`. They have a title bar, and people can move
//! them. They aren't windows: no dock shows them, and none of them is the active one. See `WINDOWS.md`.

use byo_kit::floating::Rect;
use byo_kit::motion::FIRM;

use super::*;
use crate::screens::Display;
use crate::signs::Signs;
use crate::window::{id_prefix, length, window_skin};

/// The type of these objects
pub const KIND: &str = "floating-panel";

/// In front of windows and what is at the edges of the screen, but behind menus
const ORDER: i64 = 890_000;
/// How far from the edges of the screen they are, and from what they are next to
const EDGE: f64 = 8.0;
const GAP: f64 = 6.0;
/// The same for those at the top and at the bottom of the screen
const ASIDE: f64 = 16.0;
/// How high the title bar is without a theme, and on a phone
const HEAD: f64 = 30.0;
const HEAD_ON_PHONE: f64 = 44.0;
/// How wide a panel is that doesn't say it
const WIDTH: f64 = 320.0;
/// If the content decides how high a panel is, this much of the most that it can be is enough to be below something.
const ENOUGH: f64 = 0.7;
/// How far a finger pulls one down to close it
const FAR: f64 = 80.0;
/// What is behind one on a phone can still be seen above it.
const ABOVE: f64 = 40.0;

/// The parts that are made again if the frame is another one
const PARTS: [&str; 3] = ["top", "line", "inner"];

/// Where one is that isn't next to something
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Place {
    #[default]
    Middle,
    Top,
    Bottom,
    TopRight,
}

/// Someone holds one.
struct Hold {
    seat: String,
    from: Point,
    /// Where the panel was
    at: Point,
    /// It may still be a click on something.
    is_pending: bool,
}

struct Panel {
    id: String,
    /// The start of the IDs of all its parts
    prefix: String,
    width: f64,
    height: Option<f64>,
    max_height: Option<f64>,
    anchor: Option<Rect>,
    /// The object that it is next to, and the character in that
    beside: Option<(String, Option<String>)>,
    /// Nobody has said yet where that is.
    is_waiting: bool,
    place: Place,
    is_transient: bool,
    /// The window that it belongs to
    parent: Option<String>,
    /// Where someone has put it
    moved: Option<Point>,
    hold: Option<Hold>,
    /// How much further down it is on a phone, as someone pulls it
    lower: f64,
    /// How large all of it is, as the compositor says
    size: Size,
    /// It draws the title bar and the frame, if a theme wants one.
    frame: Window,
    on_phone: bool,
    /// For how many screens there is something that notices a press next to it
    catches: usize,
    /// What was drawn last
    drawn: Vec<u8>,
}

#[derive(Default)]
pub struct Panels {
    /// The one in front is the last.
    list: Vec<Panel>,
    /// Those that the compositor was asked about
    asked: HashMap<u64, String>,
    /// Where people have put those that aren't next to something, for the next time
    places: HashMap<String, Point>,
}

/// Where a panel is drawn
#[derive(Debug, Clone, Copy, PartialEq)]
struct Spot {
    left: f64,
    width: f64,
    /// Its upper edge, or the lower one if it is above something
    top: Option<f64>,
    bottom: f64,
    /// How high it is, if its content doesn't decide that, and how high it can be
    height: Option<f64>,
    most: f64,
}

impl Spot {
    fn at(&self, height: f64) -> Point {
        Point {
            x: self.left,
            y: self
                .top
                .unwrap_or(self.bottom - self.height.unwrap_or(height)),
        }
    }
}

/// What the daemon knows about where a panel is
struct Around {
    /// What it is on, if that isn't clear otherwise
    device: Option<Prop>,
    accent: Option<Prop>,
    order: i64,
    is_hidden: bool,
    /// It isn't known yet where it belongs.
    is_unseen: bool,
    /// What a press next to it is noticed on
    screens: Vec<Area>,
    /// The height of the main screen, which everything at the top level is in
    screen: f64,
    /// What is below its content on a phone
    foot: f64,
    /// It is above a keyboard that a finger pulls down.
    is_pulled: bool,
}

/// An area without this much at each side
fn within(area: Area, side: f64, top: f64, bottom: f64) -> Area {
    Area {
        at: Point {
            x: area.at.x + side,
            y: area.at.y + top,
        },
        size: Size {
            w: (area.size.w - 2.0 * side).max(0.0),
            h: (area.size.h - top - bottom).max(0.0),
        },
    }
}

/// As close to `v` as something fits that is this large
fn limit(v: f64, size: f64, start: f64, all: f64) -> f64 {
    v.min(start + all - size).max(start).round()
}

/// Below something, or above it if there is more space
fn beside(anchor: Rect, free: Area, width: f64, wanted: Option<f64>, enough: f64) -> Spot {
    let (start, end) = (free.at.y, free.at.y + free.size.h);
    // What it is about can be outside, if someone has scrolled since.
    let y = anchor.y.min(end - anchor.height).max(start);
    let top = (y + anchor.height + GAP).max(start);
    let (below, above) = (end - top, y - GAP - start);
    let is_below = below >= enough || below >= above;
    let space = if is_below { below } else { above };
    Spot {
        left: limit(anchor.x, width, free.at.x, free.size.w),
        width,
        top: is_below.then(|| top.round()),
        bottom: (y - GAP).round(),
        height: None,
        most: wanted.map_or(space, |w| w.min(space)).max(0.0),
    }
}

impl Panel {
    fn new(id: &str) -> Self {
        let mut frame = Window::new(id);
        // No window has a prefix like this.
        frame.prefix = format!("panel_{}", id_prefix(id));
        // It only has the button that closes it.
        (frame.is_dialog, frame.resizable, frame.active) = (true, false, true);
        Self {
            id: id.to_owned(),
            prefix: frame.prefix.clone(),
            width: WIDTH,
            height: None,
            max_height: None,
            anchor: None,
            beside: None,
            is_waiting: false,
            place: Place::default(),
            is_transient: false,
            parent: None,
            moved: None,
            hold: None,
            lower: 0.0,
            size: Size::default(),
            frame,
            on_phone: false,
            catches: 0,
            drawn: Vec::new(),
        }
    }

    fn part(&self, name: &str) -> String {
        format!("{}-{name}", self.prefix)
    }

    /// Read what it should be like. Returns whether it is next to another object than before.
    fn read(&mut self, props: &[Prop]) -> bool {
        let client = self.id.split(':').next().unwrap_or_default();
        let named = |name: &str| {
            let id = prop(props, name).filter(|id| !id.is_empty())?;
            Some(match id.contains(':') {
                true => id.to_owned(),
                false => format!("{client}:{id}"),
            })
        };
        let size = |name| number(props, name).filter(|n| n.is_finite() && *n > 0.0);
        let index = prop(props, "index").map(str::to_owned);
        let beside = named("at").map(|at| (at, index));
        let parent = named("parent");
        self.width = size("width").unwrap_or(WIDTH);
        (self.height, self.max_height) = (size("height"), size("max-height"));
        self.place = match prop(props, "place") {
            Some("top") => Place::Top,
            Some("bottom") => Place::Bottom,
            Some("top-right") => Place::TopRight,
            _ => Place::Middle,
        };
        self.is_transient = flag(props, "transient");
        self.parent = parent;
        prop(props, "title")
            .unwrap_or_default()
            .clone_into(&mut self.frame.title);
        let anchor = prop(props, "anchor").and_then(Rect::parse);
        if anchor.is_some() || beside.is_none() {
            (self.anchor, self.beside, self.is_waiting) = (anchor, None, false);
            return false;
        }
        let is_other = self.beside != beside;
        self.beside = beside;
        is_other
    }

    /// Its title bar needs to know how wide it is.
    fn use_size(&mut self, spot: &Spot) {
        self.frame.size = Size {
            w: spot.width,
            h: spot.most,
        };
    }

    fn has_frame(&self) -> bool {
        !self.on_phone && self.frame.look.has_frame()
    }

    /// Whether its title bar is the one of small windows. Those with beads have it without a frame.
    fn has_window_bar(&self) -> bool {
        !self.on_phone && (self.frame.look.has_frame() || self.frame.look.signs == Signs::Beads)
    }

    fn bar(&self) -> f64 {
        match (self.on_phone, self.has_window_bar()) {
            (true, _) => HEAD_ON_PHONE,
            (_, true) => self.frame.look.bar(),
            _ => HEAD,
        }
    }

    /// How much of the frame is outside of it: at the sides, above and below
    fn outside(&self) -> (f64, f64, f64) {
        match self.has_frame() {
            true => {
                let (side, top) = self.frame.look.frame();
                (side, top, self.frame.look.frame_bottom())
            }
            false => (0.0, 0.0, 0.0),
        }
    }

    /// Events are only asked for while they matter, as there are many of them.
    fn events(&self) -> &'static str {
        match self.hold {
            Some(_) => {
                "keydown, pointerdown, resize, pointermove, pointerup, pointerleave, lostpointercapture"
            }
            None => "keydown, pointerdown, resize",
        }
    }

    fn root_props(&self, spot: &Spot, around: &Around) -> Vec<Prop> {
        let look = match (self.on_phone, self.has_frame()) {
            (true, _) => "skin-floating-panel rounded-b-none",
            (_, true) => window_skin(true),
            _ => "skin-floating-panel",
        };
        let class = format!(
            "absolute flex-col pointer-events-auto pb-[{}px] {look}",
            around.foot
        );
        let mut props = vec![
            Prop::val("class", class),
            Prop::val("events", self.events()),
            length("left", spot.left),
            length("width", spot.width),
            length("max-height", spot.most),
        ];
        props.push(match spot.top {
            Some(top) => length("top", top),
            None => length("bottom", around.screen - spot.bottom),
        });
        props.extend(spot.height.map(|h| length("height", h)));
        props.extend(around.accent.clone());
        if self.on_phone {
            props.push(length("translate-y", self.lower));
            let away = format!("translate-y-[{}px]", spot.most.round());
            props.push(Prop::val("enter", away.clone()));
            props.push(Prop::val("exit", away));
            let mut moves = Vec::new();
            if self.hold.is_none() {
                moves.push("transform 200ms ease-out".to_owned());
            }
            // As the keyboard below it does
            if !around.is_pulled {
                moves.push(format!("bottom {}", FIRM.name()));
            }
            let moves = match moves.is_empty() {
                true => "none".to_owned(),
                false => moves.join(", "),
            };
            props.push(Prop::val("transition", moves));
        }
        props
    }

    /// The title bar without a frame: the title, and the button that closes it. That is the dot that
    /// windows have, and on phones, which don't have those, a cross.
    fn draw_head<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        let bar = self.bar();
        let (class, button) = match self.on_phone {
            true => ("text-base font-semibold", "w-8 h-8"),
            false => ("text-xs font-semibold", "w-5 h-5"),
        };
        let ends = if self.on_phone {
            "gap-2 ps-3 pe-1.5"
        } else {
            "gap-1 px-1.5"
        };
        let head = [
            Prop::val(
                "class",
                format!(
                    "relative dir-auto w-full flex-row items-center {ends} shrink-0 skin-floating-panel-title"
                ),
            ),
            length("height", bar),
            Prop::val("events", "pointerdown"),
            Prop::val("touch-action", "none"),
        ];
        em.upsert_with("view", &self.part("head"), &head, |em| {
            let is_right = self.frame.groups().iter().any(|g| g.is_right);
            if self.on_phone {
                let class = "absolute left-0 top-1.5 w-full flex-row justify-center \
                             pointer-events-none";
                let grip = [Prop::val("class", class)];
                em.upsert_with("view", &self.part("grip"), &grip, |em| {
                    let class = "w-9 h-[5px] rounded-full bg-fg/25";
                    em.upsert("view", &self.part("grippill"), &[Prop::val("class", class)])
                })?;
            }
            let title = [
                Prop::val("content", self.frame.title.clone()),
                Prop::val(
                    "class",
                    format!(
                        "flex-1 min-w-0 truncate pointer-events-none {class} skin-floating-panel-label"
                    ),
                ),
            ];
            if !self.on_phone && !is_right {
                self.draw_dot(em)?;
            }
            em.upsert("text", &self.part("title"), &title)?;
            if !self.on_phone {
                return if is_right { self.draw_dot(em) } else { Ok(()) };
            }
            let usage = self.frame.usage;
            let mut look = "skin-floating-panel-close".to_owned();
            for (state, counts) in [("hover", usage.at.is_some()), ("pressed", usage.is_down)] {
                if counts {
                    look += &format!(" skin-floating-panel-close-{state}");
                }
            }
            let class = format!("{button} flex-row items-center justify-center shrink-0 {look}");
            let shut = [
                Prop::val("class", class),
                Prop::val(
                    "events",
                    "pointerdown,pointerup,click,pointerenter,pointerleave",
                ),
            ];
            em.upsert_with("view", &self.part("close"), &shut, |em| {
                // Icons of a theme can have any color, so it is two lines.
                let place = [Prop::val("class", "relative w-3 h-3 pointer-events-none")];
                em.upsert_with("view", &self.part("sign"), &place, |em| {
                    for (name, turn) in [("sign-a", "45deg"), ("sign-b", "-45deg")] {
                        let line = "absolute left-0 top-[4px] w-3 h-[3.5px] rounded-full border border-transparent";
                        let line = [
                            Prop::val("class", format!("{line} skin-floating-panel-sign")),
                            Prop::val("rotate", turn),
                        ];
                        em.upsert("view", &self.part(name), &line)?;
                    }
                    Ok(())
                })
            })
        })
    }

    fn draw_dot<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        for group in self.frame.groups() {
            let props = [
                Prop::val("class", "relative flex-row px-px w-6 h-6 shrink-0"),
                Prop::val("events", "pointerenter,pointerleave"),
            ];
            em.upsert_with("view", &self.part(group.name), &props, |em| {
                self.frame.draw_dots(em, &group)
            })?;
        }
        Ok(())
    }

    fn draw<W: Write>(
        &self,
        spot: &Spot,
        around: &Around,
        em: &mut Emitter<W>,
        is_answer: bool,
    ) -> io::Result<()> {
        let hidden = if around.is_hidden { " hidden" } else { "" };
        let class = format!("absolute left-0 top-0 w-full h-full pointer-events-none{hidden}");
        let mut wrap = vec![
            Prop::val("class", class),
            Prop::val("order", around.order.to_string()),
            // What it is for can still get text then.
            Prop::flag("focus-over"),
            length("opacity", if around.is_unseen { 0.0 } else { 1.0 }),
        ];
        wrap.extend(around.device.clone());
        em.upsert_with("view", &self.part("wrap"), &wrap, |em| {
            for (i, screen) in around.screens.iter().enumerate() {
                let props = [
                    Prop::val("class", "absolute pointer-events-auto"),
                    Prop::val("events", "pointerdown"),
                    length("left", screen.at.x),
                    length("top", screen.at.y),
                    length("width", screen.size.w),
                    length("height", screen.size.h),
                ];
                em.upsert("view", &self.part(&format!("catch{i}")), &props)?;
            }
            let root = self.root_props(spot, around);
            em.upsert_with("view", &self.part("root"), &root, |em| {
                // It keeps its height if there is little space.
                let top = [Prop::val("class", "w-full flex-col shrink-0")];
                em.upsert_with("view", &self.part("top"), &top, |em| {
                    match self.has_window_bar() {
                        true => self.frame.expand_bar(em),
                        false => self.draw_head(em),
                    }
                })?;
                let look = match self.has_window_bar() {
                    true => "skin-window-content",
                    false => "skin-floating-panel-content",
                };
                let class = format!("w-full flex-auto min-h-0 flex-col {look}");
                self.frame
                    .put_content(em, &[Prop::val("class", class)], is_answer)?;
                if self.has_frame() {
                    self.frame.expand_line(em)?;
                    em.upsert("view", &self.part("inner"), &self.frame.inner_props())?;
                }
                Ok(())
            })
        })
    }
}

impl Daemon {
    fn panel_at(&self, id: &str) -> Option<usize> {
        self.panels.list.iter().position(|p| p.id == id)
    }

    /// The window that a panel is in front of. Apps only get that for their own windows.
    fn window_of_panel(&self, panel: &Panel) -> (bool, Option<&String>) {
        let client = |id: &str| id.split(':').next().unwrap_or_default().to_owned();
        let own = client(&panel.id);
        let is_app = own.starts_with("app-") || own.starts_with("attached-");
        let parent = panel.parent.as_ref();
        let parent = parent.and_then(|p| self.windows.get_key_value(p));
        let parent = parent.map(|(id, _)| id);
        if !is_app {
            return (parent.is_some(), parent);
        }
        let parent = parent.filter(|p| client(p) == own);
        let last = || self.stack.iter().rev().find(|w| client(w) == own);
        (true, parent.or_else(last))
    }

    /// The part of a screen that a panel can be in, with its frame
    fn space_for_panel(&self, panel: &Panel, at: Point, edge: f64) -> Area {
        let free = self.free(self.desktop_at(at));
        let (side, top, bottom) = panel.outside();
        within(free, side + edge, top + edge, bottom + edge)
    }

    /// A space of the screen that a panel is on: that of its window, or else of what it is next to
    fn space_of_panel(&self, panel: &Panel) -> u64 {
        if let Some(window) = self.window_of_panel(panel).1 {
            return self.windows[window].space;
        }
        let anchor = panel.anchor.map(|a| Point {
            x: a.x + a.width / 2.0,
            y: a.y + a.height / 2.0,
        });
        match panel.moved.or(anchor).filter(|_| self.is_mixed()) {
            Some(at) => self.spaces.shown_on(&self.display_at(at).key),
            None => self.spaces.current,
        }
    }

    fn spot(&self, panel: &Panel) -> Spot {
        let bar = panel.bar();
        let height = panel.height.map(|h| h + bar);
        let wanted = height.or(panel.max_height.map(|h| h + bar));
        let space = self.space_of_panel(panel);
        if self.display(space).is_phone() {
            let space = self.phone_space(space);
            let Area { at, size } = space.screen;
            let foot = if space.keyboard > 0.0 {
                0.0
            } else {
                self.home_height()
            };
            let most = (size.h - space.top - ABOVE - space.keyboard).max(HEAD_ON_PHONE);
            let (from, width) = space.sheet();
            return Spot {
                left: at.x + from,
                width,
                top: None,
                bottom: at.y + size.h - space.keyboard,
                height: height.map(|h| (h + foot).min(most)),
                most: wanted.map_or(most, |w| (w + foot).min(most)),
            };
        }
        if let Some(at) = panel.moved {
            let middle = Point {
                x: at.x + panel.width / 2.0,
                y: at.y + panel.size.h / 2.0,
            };
            let free = self.space_for_panel(panel, middle, 0.0);
            let width = panel.width.min(free.size.w);
            let height = height.map(|h| h.min(free.size.h));
            let shown = height.unwrap_or(panel.size.h).min(free.size.h);
            return Spot {
                left: limit(at.x, width, free.at.x, free.size.w),
                width,
                top: Some(limit(at.y, shown, free.at.y, free.size.h)),
                bottom: 0.0,
                height,
                most: wanted.map_or(free.size.h, |w| w.min(free.size.h)),
            };
        }
        if let Some(anchor) = panel.anchor {
            let middle = Point {
                x: anchor.x + anchor.width / 2.0,
                y: anchor.y + anchor.height / 2.0,
            };
            let free = self.space_for_panel(panel, middle, EDGE);
            let width = panel.width.min(free.size.w);
            let enough = match (height, panel.max_height) {
                (Some(height), _) => height,
                (_, Some(most)) => bar + most * ENOUGH,
                _ => free.size.h / 2.0,
            };
            // The frame doesn't cover it either.
            let (_, over, under) = panel.outside();
            let anchor = Rect {
                y: anchor.y - under,
                height: anchor.height + over + under,
                ..anchor
            };
            let mut spot = beside(anchor, free, width, wanted, enough);
            spot.height = height.map(|h| h.min(spot.most));
            return spot;
        }
        let (side, over, under) = panel.outside();
        let free = within(self.free(space), side + EDGE, over + EDGE, under + EDGE);
        let width = panel.width.min(free.size.w);
        let middle = free.at.x + (free.size.w - width) / 2.0;
        let (start, all) = (free.at.y, free.size.h);
        let most = |space: f64| wanted.map_or(space, |w| w.min(space)).max(0.0);
        let (left, top, bottom, most) = match (panel.place, height) {
            (Place::Middle, Some(h)) => {
                let shift = ((all - h) / 2.0).max(0.0);
                (middle, Some(start + shift), 0.0, most(all))
            }
            // One that gets higher goes on downwards.
            (Place::Middle, None) => (middle, Some(start + all / 4.0), 0.0, most(all * 0.75)),
            (Place::Top, _) => (middle, Some(start + ASIDE), 0.0, most(all - ASIDE)),
            (Place::Bottom, _) => (middle, None, start + all - ASIDE, most(all - ASIDE)),
            (Place::TopRight, _) => {
                let right = free.at.x + free.size.w - width;
                (right, Some(start), 0.0, most(all))
            }
        };
        Spot {
            left: left.round(),
            width,
            top: top.map(f64::round),
            bottom: bottom.round(),
            height: height.map(|h| h.min(most)),
            most,
        }
    }

    fn around_panel(&self, index: usize, panel: &Panel) -> Around {
        let space = self.space_of_panel(panel);
        let is_phone = self.display(space).is_phone();
        let (is_bound, id) = self.window_of_panel(panel);
        let window = id.map(|id| &self.windows[id]);
        let is_shown = |w: &Window| {
            let is_there = !w.minimized && self.spaces.is_shown(w.space);
            is_phone || (is_there && self.overview.is_none())
        };
        // It is one of a window that one doesn't see, as someone uses another one on that phone.
        let is_behind = |w: &String| {
            let page = self.page_of(w);
            is_phone && self.has_desk() && !self.shows_page(&page)
        };
        // On a phone, there is only one app at a time.
        let order = match window.filter(|_| is_bound && !is_phone) {
            Some(window) => window.order + 5,
            None => ORDER + index as i64,
        };
        let catches = panel.is_transient && (is_phone || panel.moved.is_none());
        let screens: Vec<Area> = match catches {
            true => {
                let here = self.display(space);
                let is_near = |d: &&Display| match is_phone {
                    true => d.key == here.key,
                    false => !d.is_phone(),
                };
                let near = self.displays.iter().filter(is_near);
                near.map(|d| d.area).collect()
            }
            false => Vec::new(),
        };
        let has_keyboard = is_phone && self.phone_space(space).keyboard > 0.0;
        let device = match is_phone {
            true => Some(Prop::val("device", self.display(space).device.clone())),
            false => self.desk_device(),
        };
        Around {
            device,
            accent: self.accent_near(&panel.id, panel.parent.as_deref()),
            order,
            is_hidden: is_bound && (!window.is_some_and(is_shown) || id.is_some_and(is_behind)),
            is_unseen: panel.is_waiting || !self.knows_screen(),
            screens,
            screen: self.size.h,
            is_pulled: is_phone && self.phone_space(space).is_pulled,
            foot: if is_phone && !has_keyboard {
                self.home_height()
            } else {
                0.0
            },
        }
    }

    /// Someone wants a panel, or another one than before.
    pub fn expand_panel(&mut self, seq: u64, id: &str, props: &[Prop]) -> io::Result<()> {
        let index = match self.panel_at(id) {
            Some(index) => index,
            None => {
                let mut panel = Panel::new(id);
                if let Some(saved) = self.saved.remove(id) {
                    let at = number(&saved, "x").zip(number(&saved, "y"));
                    panel.moved = at.map(|(x, y)| Point { x, y });
                } else if prop(props, "anchor").is_none() && prop(props, "at").is_none() {
                    panel.moved = self.panels.places.get(id).copied();
                }
                self.panels.list.push(panel);
                self.panels.list.len() - 1
            }
        };
        let is_first = self.panels.list[index].drawn.is_empty();
        let was_moved = is_first && self.panels.list[index].moved.is_some();
        let is_other = self.panels.list[index].read(props);
        self.look_at_panel(index);
        let mut question = None;
        if is_other && let Some((target, index_in)) = self.panels.list[index].beside.clone() {
            self.panels.list[index].is_waiting = is_first;
            let seq = self.zooms.next_seq();
            self.panels.asked.insert(seq, id.to_owned());
            let props: Vec<Prop> = index_in
                .map(|i| Prop::val("index", i))
                .into_iter()
                .collect();
            question = Some((seq, target, props));
        }
        let panel = &self.panels.list[index];
        let (spot, around) = (self.spot(panel), self.around_panel(index, panel));
        let panel = &mut self.panels.list[index];
        // All that it has is in the answer.
        panel.catches = around.screens.len();
        panel.use_size(&spot);
        let mut drawn = Vec::new();
        panel.draw(&spot, &around, &mut Emitter::new(&mut drawn), false)?;
        panel.drawn = drawn;
        let panel = &self.panels.list[index];
        Emitter::new(&mut self.out).frame(|em| {
            em.expanded_with(seq, |em| panel.draw(&spot, &around, em, true))?;
            match &question {
                Some((seq, target, props)) => em.request("measure", *seq, target, props),
                None => Ok(()),
            }
        })?;
        match was_moved {
            true => self.emit("moved", id, &[]),
            false => Ok(()),
        }
    }

    /// The compositor says where something is that a panel is next to. Returns whether it was about one.
    pub fn measured_for_panel(&mut self, seq: u64, props: &[Prop]) -> bool {
        let Some(id) = self.panels.asked.remove(&seq) else {
            return false;
        };
        if let Some(index) = self.panel_at(&id) {
            let panel = &mut self.panels.list[index];
            panel.is_waiting = false;
            // An older answer doesn't count if it has been told since.
            if panel.beside.is_some() {
                panel.anchor = Rect::measured(props).or(panel.anchor);
            }
        }
        true
    }

    pub fn close_panel(&mut self, id: &str) -> io::Result<()> {
        self.saved.remove(id);
        self.panels.asked.retain(|_, p| p != id);
        let Some(index) = self.panel_at(id) else {
            return Ok(());
        };
        let panel = self.panels.list.remove(index);
        let Some(moved) = panel.moved else {
            return Ok(());
        };
        if panel.anchor.is_none() && panel.beside.is_none() {
            self.panels.places.insert(id.to_owned(), moved);
        }
        Emitter::new(&mut self.out).frame(|em| em.destroy("state", &panel.part("state")))
    }

    /// Give a panel the frame that windows have now. Returns whether that is another one.
    fn look_at_panel(&mut self, index: usize) -> bool {
        let space = self.space_of_panel(&self.panels.list[index]);
        let on_phone = self.display(space).is_phone();
        let look = match on_phone {
            true => self.look.on_phone().small(),
            false => self.look.small(),
        };
        let panel = &mut self.panels.list[index];
        let is_other = panel.frame.look != look || panel.on_phone != on_phone;
        (panel.frame.look, panel.on_phone) = (look, on_phone);
        if is_other {
            // What it was held by is gone.
            (panel.hold, panel.lower) = (None, 0.0);
            panel.frame.usage = Use::default();
        }
        is_other
    }

    /// Draw those again that are somewhere else now, or look different.
    pub fn draw_panels(&mut self) -> io::Result<()> {
        for index in 0..self.panels.list.len() {
            let is_other = self.look_at_panel(index);
            let panel = &self.panels.list[index];
            let (spot, around) = (self.spot(panel), self.around_panel(index, panel));
            let panel = &mut self.panels.list[index];
            panel.use_size(&spot);
            let mut drawn = Vec::new();
            panel.draw(&spot, &around, &mut Emitter::new(&mut drawn), false)?;
            if drawn == panel.drawn && !is_other {
                continue;
            }
            let mut gone: Vec<String> = (around.screens.len()..panel.catches)
                .map(|i| panel.part(&format!("catch{i}")))
                .collect();
            if is_other {
                gone.extend(PARTS.map(|name| panel.part(name)));
            }
            panel.catches = around.screens.len();
            Emitter::new(&mut self.out).frame(|em| {
                gone.iter().try_for_each(|part| em.destroy("view", part))?;
                em.raw(&drawn)
            })?;
            panel.drawn = drawn;
        }
        Ok(())
    }

    /// Events of the parts of panels. `None` if it is for something else.
    pub fn panel_event(
        &mut self,
        kind: &str,
        part: &str,
        props: &[Prop],
    ) -> io::Result<Option<bool>> {
        let part = part.split_once(':').map_or(part, |(_, id)| id);
        if !part.starts_with("panel_") {
            return Ok(None);
        }
        // One ID can be the start of another one.
        let rest = |p: &Panel| part.strip_prefix(&*p.prefix)?.strip_prefix('-');
        let all = self.panels.list.iter().enumerate();
        let found = all
            .filter_map(|(i, p)| Some((i, rest(p)?)))
            .min_by_key(|(_, rest)| rest.len());
        let Some((index, part)) = found else {
            return Ok(Some(false));
        };
        let seat = prop(props, "seat").unwrap_or_default();
        let is_primary = prop(props, "button").is_none_or(|b| b == "0");
        let is_touch = prop(props, "pointer-type") == Some("touch");
        let panel = &mut self.panels.list[index];
        let id = panel.id.clone();
        let handled = match (kind, part) {
            ("pointerdown", catch) if catch.starts_with("catch") => {
                self.ask_to_close(&id, seat)?;
                true
            }
            ("resize", "root") => {
                let side = |name| number(props, name).unwrap_or(0.0);
                panel.size = Size {
                    w: side("width"),
                    h: side("height"),
                };
                true
            }
            // Whoever draws what is in it didn't want it.
            ("keydown", "root") if prop(props, "key") == Some("Escape") => {
                self.ask_to_close(&id, seat)?;
                true
            }
            ("pointerenter", "buttons" | "buttons2") => {
                panel.frame.usage.is_open = true;
                true
            }
            ("pointerleave", "buttons" | "buttons2") => {
                panel.frame.usage = Use::default();
                true
            }
            ("pointerenter", "close") => {
                (panel.frame.usage.at, panel.frame.usage.is_down) = (Some("close"), false);
                true
            }
            ("pointerleave", "close") => {
                (panel.frame.usage.at, panel.frame.usage.is_down) = (None, false);
                true
            }
            ("pointerdown", "close") => {
                if is_primary {
                    (panel.frame.usage.at, panel.frame.usage.is_down) = (Some("close"), true);
                }
                true
            }
            ("pointerup", "close") => {
                panel.frame.usage.is_down = false;
                true
            }
            ("click", "close") => {
                panel.frame.usage = Use::default();
                self.ask_to_close(&id, seat)?;
                true
            }
            ("pointerdown", "bar" | "head") => {
                if is_primary {
                    self.hold_panel(index, seat, point(props));
                }
                true
            }
            ("dblclick", "bar") => true,
            // Nobody in it wanted that, so this is its background.
            ("pointerdown", "root") => {
                let is_free = is_primary && !is_touch && !flag(props, "on-draggable");
                match is_free && !panel.on_phone {
                    true => self.hold_panel(index, seat, point(props)),
                    false => self.raise_panel(index),
                }
                false
            }
            ("pointermove" | "pointerleave", "root") => {
                let is_held = panel.hold.as_ref().is_some_and(|h| h.seat == seat);
                match is_held {
                    // The button was released somewhere else.
                    true if prop(props, "buttons").is_none_or(|b| b == "0") => {
                        self.drop_panel(index)?;
                    }
                    true => self.drag_panel(index, point(props))?,
                    false => {}
                }
                is_held
            }
            ("pointerup" | "lostpointercapture", "root") => {
                // Losing the capture isn't about any seat.
                let holds = |h: &Hold| seat.is_empty() || h.seat == seat;
                let is_held = panel.hold.as_ref().is_some_and(holds);
                if is_held {
                    self.drop_panel(index)?;
                }
                is_held
            }
            _ => false,
        };
        Ok(Some(handled))
    }

    fn ask_to_close(&mut self, id: &str, seat: &str) -> io::Result<()> {
        let seat = (!seat.is_empty()).then(|| Prop::val("seat", seat));
        self.emit("close", id, seat.as_slice())
    }

    /// Bring a panel to the front of the others.
    fn raise_panel(&mut self, index: usize) {
        let panel = self.panels.list.remove(index);
        self.panels.list.push(panel);
    }

    /// Someone has pressed what moves a panel.
    fn hold_panel(&mut self, index: usize, seat: &str, from: Point) {
        self.raise_panel(index);
        let index = self.panels.list.len() - 1;
        let panel = &self.panels.list[index];
        let at = self.spot(panel).at(panel.size.h);
        self.panels.list[index].hold = Some(Hold {
            seat: seat.to_owned(),
            from,
            at,
            is_pending: true,
        });
    }

    fn drag_panel(&mut self, index: usize, to: Point) -> io::Result<()> {
        let panel = &mut self.panels.list[index];
        let root = panel.part("root");
        let Some(hold) = &mut panel.hold else {
            return Ok(());
        };
        let (dx, dy) = (to.x - hold.from.x, to.y - hold.from.y);
        if hold.is_pending && dx.abs().max(dy.abs()) < CLICK {
            return Ok(());
        }
        let is_first = std::mem::take(&mut hold.is_pending);
        let mut is_new = false;
        if panel.on_phone {
            panel.lower = dy.max(0.0);
        } else {
            is_new = panel.moved.is_none();
            panel.moved = Some(Point {
                x: hold.at.x + dx,
                y: hold.at.y + dy,
            });
        }
        let id = panel.id.clone();
        if is_first {
            let none: [Prop; 0] = [];
            Emitter::new(&mut self.out).frame(|em| em.message("capture", &root, &none))?;
        }
        match is_new {
            true => self.emit("moved", &id, &[]),
            false => Ok(()),
        }
    }

    fn drop_panel(&mut self, index: usize) -> io::Result<()> {
        let spot = self.spot(&self.panels.list[index]);
        let panel = &mut self.panels.list[index];
        let Some(hold) = panel.hold.take() else {
            return Ok(());
        };
        let lower = std::mem::take(&mut panel.lower);
        if hold.is_pending {
            return Ok(());
        }
        let id = panel.id.clone();
        if panel.on_phone {
            return match lower > FAR {
                true => self.ask_to_close(&id, &hold.seat),
                false => Ok(()),
            };
        }
        // It may have been pulled further than the edge of the screen.
        let at = spot.at(panel.size.h);
        panel.moved = Some(at);
        let state = panel.part("state");
        let props = [Prop::val("for", id), length("x", at.x), length("y", at.y)];
        Emitter::new(&mut self.out).frame(|em| em.upsert("state", &state, &props))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(w: f64, h: f64) -> Area {
        let all = Area {
            at: Point::default(),
            size: Size { w, h },
        };
        within(all, EDGE, EDGE, EDGE)
    }

    fn caret(x: f64, y: f64) -> Rect {
        Rect {
            x,
            y,
            width: 0.0,
            height: 20.0,
        }
    }

    #[test]
    fn next_to_something() {
        let free = area(1280.0, 800.0);
        let at = |x, y, h| {
            let spot = beside(caret(x, y), free, 380.0, Some(h), h);
            (spot.at(h).x, spot.at(h).y, spot.most)
        };
        assert_eq!(at(100.0, 100.0, 300.0), (100.0, 126.0, 300.0));
        // There is more space above it.
        assert_eq!(at(1200.0, 700.0, 300.0), (892.0, 394.0, 300.0));
        // It doesn't fit anywhere, and doesn't cover what it is about.
        assert_eq!(at(100.0, 380.0, 700.0), (100.0, 406.0, 386.0));
        // That is outside.
        assert_eq!(at(100.0, 5000.0, 300.0).1, 466.0);
        assert_eq!(at(-50.0, -90.0, 300.0), (8.0, 34.0, 300.0));
    }
}

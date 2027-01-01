//! Windows on a phone: each fills the screen, and dialogs come from below. What a window was on the desktop stays in
//! [`Window`] as it is, but for its size, so it is back there as soon as this isn't a phone any more. See “On a phone” in
//! `WINDOWS.md`.

use std::io::{self, Write};
use std::time::Instant;

use byo::emitter::Emitter;
use byo::protocol::{EventKind, Prop};
use byo_kit::motion::FIRM;
use byo_kit::out::{flag, val};

use crate::cards::View;
use crate::controls::{Covered, Sheets, Use};
use crate::density::Density;
use crate::drag_sheet::Glide;
use crate::menubar::MENUS_BUTTON;
use crate::origin::Origin;
use crate::views::Shift;
use crate::window::{Area, Decorations, Mode, Point, Size, Window, length, window_skin};
use crate::{Daemon, prop};

/// How much of the screen belongs to the bar at the bottom, with which one goes home
pub const HOME: f64 = 20.0;
/// How high the row with the title is, above apps that don't know what to do below the status bar
const ROW: f64 = 44.0;
/// What one can pull a sheet down with, at its top
const GRIP: f64 = 20.0;
/// What one sees at least of what is behind the highest sheet, below the status bar
const LOOKS_OUT: f64 = 10.0;
/// The least space around a question in the middle of the screen, and how wide it is at most
const AROUND: f64 = 24.0;
const DIALOG: f64 = 560.0;
/// How far a sheet goes on below the screen, so that nothing is there when someone pulls it up a bit
const BELOW: f64 = 60.0;
/// A sheet that covers less of the screen, and that nothing waits for, leaves what is behind it as it is.
const SMALL: f64 = 0.55;
/// How wide a sheet is at most on a phone that is on its side
const SHEET: f64 = 640.0;
/// What fills the screen is above the status bar, which has 656000.
const ABOVE_ALL: i64 = 660_000;
/// Questions about no window are above that and all panels, but below the keyboard, which has 895000.
pub const ALONE: i64 = 892_000;

/// The parts of the frame that only phones have
const GRIP_PART: &str = "grip";
const ROW_PART: &str = "row";
const DIM_PART: &str = "dim";

/// The screen of a phone, and what covers its edges
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Space {
    pub screen: Area,
    /// What it is, such as `phone`
    device: &'static str,
    /// The status bar
    pub top: f64,
    /// The bar at the bottom
    bottom: f64,
    /// How high the keyboard is now, together with that bar
    pub keyboard: f64,
    /// A finger pulls the keyboard down, and everything has to stay right above it.
    pub is_pulled: bool,
    /// What a camera covers at the left and right if the phone is on its side
    sides: (f64, f64),
}

impl Space {
    fn covered(&self) -> f64 {
        self.bottom.max(self.keyboard)
    }

    /// Where something begins that comes from below, and how wide it is
    pub fn sheet(&self) -> (f64, f64) {
        let Size { w, h } = self.screen.size;
        if w <= h {
            return (0.0, w);
        }
        let room = (w - self.sides.0 - self.sides.1).max(1.0);
        let width = room.min(SHEET);
        (self.sides.0 + ((room - width) / 2.0).round(), width)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    /// It fills the screen, and is one of the cards.
    #[default]
    Page,
    /// It comes from below, or is in the middle, and belongs to another one. Questions about no window belong to none.
    Sheet,
}

/// Where a window is on a phone
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Place {
    pub kind: Kind,
    /// What it is on, such as `phone`, and how high the screen of that is
    pub device: &'static str,
    screen: f64,
    /// All of it, on the screen. A sheet goes on below that.
    pub frame: Area,
    /// Where the content is in it, before it is scaled around its middle
    pub content: Area,
    pub scale: f64,
    /// Where the row with the title begins, if there is one
    row: Option<f64>,
    /// How much of the frame is left free at the left and right, for a camera
    sides: (f64, f64),
    /// How much of the content is covered at the top and at the bottom, if something is on top of it
    safe: Option<(f64, f64)>,
    /// How much lower a sheet rests than if all of it could be seen
    pub lower: f64,
    /// The same for half the height of the screen, if it stops there. It may be higher now.
    pub half: f64,
    /// How large the app should make its content, if it can
    asks: Option<Size>,
    pub most: Size,
    /// It is in the middle of the screen instead of at its lower end.
    pub is_middle: bool,
    /// How high the keyboard is that it makes space for
    keyboard: f64,
    /// It gets to its place as the keyboard does, as that has come or left.
    glides: bool,
}

impl Place {
    /// How much of the screen a sheet takes if all of it can be seen
    pub fn height(&self) -> f64 {
        match self.is_middle {
            true => self.frame.size.h,
            false => self.frame.size.h - BELOW,
        }
    }
}

/// What a window has on a phone, besides what it had on the desktop
#[derive(Debug, Clone, PartialEq)]
pub struct OnPhone {
    pub place: Place,
    /// How large windows were in the theme when it came here
    pub density: Density,
    /// The window that a sheet belongs to
    pub host: Option<String>,
    /// How large its content was on the desktop, or would be there
    pub desk: Size,
    /// It has never been on the desktop.
    pub is_new: bool,
    /// How large the app wants a sheet to be
    natural: Size,
    /// The size that it was asked for last
    told: Option<Size>,
    /// All that it has heard last
    heard: Vec<Prop>,
    /// It wants the whole screen, such as for a video.
    pub is_full: bool,
    /// A sheet that can be half as high as the screen is as high as it can be.
    pub is_large: bool,
    /// Where someone holds a sheet, from where it is if all of it can be seen
    pub held: Option<f64>,
    /// How it gets where it belongs since then
    pub glide: Option<Glide>,
    /// Its app is asked to close it, and it is on its way out until then.
    pub closing: Option<Instant>,
    /// It hears of scrolling before what is in it, as that moves the sheet now.
    pub hears_scroll: bool,
    /// How dark it is, as something is in front of it
    dim: f64,
    dims_at_once: bool,
    raise: i64,
    /// Where it goes when it is closed
    exit: Option<Shift>,
}

impl OnPhone {
    pub fn new(desk: Size, is_new: bool, density: Density) -> Self {
        Self {
            place: Place::default(),
            density,
            host: None,
            desk,
            is_new,
            natural: desk,
            told: None,
            heard: Vec::new(),
            is_full: false,
            is_large: false,
            held: None,
            glide: None,
            closing: None,
            hears_scroll: false,
            dim: 0.0,
            dims_at_once: false,
            raise: 0,
            exit: None,
        }
    }

    pub fn mode_name(&self) -> &'static str {
        match self.place.kind {
            Kind::Sheet => Mode::Floating.name(),
            Kind::Page if self.is_full => Mode::Fullscreen.name(),
            Kind::Page => Mode::Maximized.name(),
        }
    }

    pub fn is_sheet(&self) -> bool {
        self.place.kind == Kind::Sheet
    }

    /// It comes from below, and people can pull it back down.
    pub fn is_pulled(&self) -> bool {
        self.is_sheet() && !self.place.is_middle
    }
}

/// Put something of this size into the middle of `room`, and make it smaller if it doesn't fit.
fn centered(size: Size, room: Area) -> (Area, f64) {
    let part = |all: f64, size: f64| all / size.max(1.0);
    let scale = part(room.size.w, size.w).min(part(room.size.h, size.h));
    let center = room.center();
    let at = Point {
        x: (center.x - size.w / 2.0).round(),
        y: (center.y - size.h / 2.0).round(),
    };
    (Area { at, size }, scale.clamp(0.05, 1.0))
}

impl Window {
    /// The app can draw it in any size.
    fn is_flexible(&self) -> bool {
        self.resizable && !self.is_picture
    }

    /// Its content goes on below what covers it.
    fn knows_covered(&self) -> bool {
        self.own == Decorations::Overlay && !self.is_picture
    }

    /// It asks something, and has buttons for the answers.
    pub fn is_question(&self) -> bool {
        self.has_heading && !self.resizable
    }

    /// Whether someone can close it without pressing something in it
    pub fn can_be_left(&self) -> bool {
        self.is_closable
    }

    /// It is a question about no window, in front of whatever there is, which can also be the home screen.
    pub fn is_alone(&self) -> bool {
        let on = self.phone.as_ref();
        on.is_some_and(|on| on.is_sheet() && on.host.is_none())
    }

    fn place_on_phone(&self, on: &OnPhone, kind: Kind, is_alone: bool, space: &Space) -> Place {
        match kind {
            Kind::Page => self.as_page(on, space),
            Kind::Sheet if self.is_middle() || is_alone => self.as_middle(space),
            Kind::Sheet => self.as_sheet(on, space),
        }
    }

    fn as_page(&self, on: &OnPhone, space: &Space) -> Place {
        let all = space.screen.size;
        let (left, right) = if on.is_full { (0.0, 0.0) } else { space.sides };
        let width = (all.w - left - right).max(1.0);
        let whole = Area {
            at: Point { x: left, y: 0.0 },
            size: Size { w: width, h: all.h },
        };
        let page = Place {
            kind: Kind::Page,
            device: space.device,
            screen: all.h,
            frame: space.screen,
            content: whole,
            scale: 1.0,
            sides: (left, right),
            most: whole.size,
            ..Place::default()
        };
        let top = if on.is_full { 0.0 } else { space.top };
        if self.knows_covered() {
            return Place {
                safe: Some((top, space.covered())),
                asks: self.resizable.then_some(whole.size),
                ..page
            };
        }
        let row = (self.own == Decorations::Bar && !on.is_full).then_some(top);
        let start = row.map_or(top, |top| top + ROW);
        let end = if on.is_full { 0.0 } else { space.bottom };
        let room = Area {
            at: Point { x: left, y: start },
            size: Size {
                w: width,
                h: (all.h - start - end).max(1.0),
            },
        };
        let asks = self.resizable.then_some(room.size);
        if self.is_flexible() {
            return Place {
                content: room,
                safe: Some((0.0, (space.covered() - end).max(0.0))),
                row,
                asks,
                most: room.size,
                ..page
            };
        }
        let (content, scale) = centered(self.size_within(room.size), room);
        Place {
            content,
            scale,
            row,
            asks,
            most: room.size,
            ..page
        }
    }

    /// Themes with dialogs in the middle of the screen want questions there on a phone, too. Everything larger comes from
    /// below, as fingers get there more easily.
    fn is_middle(&self) -> bool {
        self.look.sheets == Sheets::Box && self.is_question() && !self.is_flexible()
    }

    /// A question in the middle of what can be seen, with some space around it
    fn as_middle(&self, space: &Space) -> Place {
        let all = space.screen.size;
        let high = all.h - space.top - space.covered();
        let most = Size {
            w: (all.w - space.sides.0 - space.sides.1 - 2.0 * AROUND).clamp(1.0, DIALOG),
            h: (high - 2.0 * AROUND).max(1.0),
        };
        let room = Area {
            at: Point::default(),
            size: most,
        };
        let own = self.size_within(most);
        let (_, scale) = centered(own, room);
        let size = Size {
            w: (own.w * scale).round(),
            h: (own.h * scale).round(),
        };
        let (content, _) = centered(own, Area { size, ..room });
        Place {
            kind: Kind::Sheet,
            is_middle: true,
            device: space.device,
            screen: all.h,
            frame: Area {
                at: Point {
                    x: space.screen.at.x + ((all.w - size.w) / 2.0).round(),
                    y: space.screen.at.y + space.top + ((high - size.h) / 2.0).round(),
                },
                size,
            },
            content,
            scale,
            asks: (scale < 1.0).then_some(most),
            most,
            ..Place::default()
        }
    }

    /// As wide as the screen, unless that is on its side, and as high as what is in it, up to nearly the whole screen
    fn as_sheet(&self, on: &OnPhone, space: &Space) -> Place {
        let (from, width) = space.sheet();
        let all = Size {
            w: width,
            ..space.screen.size
        };
        let is_dialog = self.own == Decorations::Bar && !self.wants_sheet && !self.has_heading;
        let row = is_dialog.then_some(GRIP / 2.0);
        let head = row.map_or(GRIP, |top| top + ROW);
        // What goes on below what covers it gets that as well.
        let fills = self.knows_covered() && self.resizable;
        let foot = if fills { 0.0 } else { space.covered() };
        let most = Size {
            w: all.w,
            h: (all.h - space.top - LOOKS_OUT - head - foot).max(1.0),
        };
        let sheet = |high: f64, half: f64| Place {
            kind: Kind::Sheet,
            device: space.device,
            screen: all.h,
            frame: Area {
                at: Point {
                    x: space.screen.at.x + from,
                    y: space.screen.at.y + all.h - head - high - foot,
                },
                size: Size {
                    w: all.w,
                    h: head + high + foot + BELOW,
                },
            },
            row,
            half,
            lower: if on.is_large { 0.0 } else { half },
            most,
            ..Place::default()
        };
        if !self.is_flexible() {
            let room = |high: f64| Area {
                at: Point { x: 0.0, y: head },
                size: Size { w: all.w, h: high },
            };
            let own = self.size_within(most);
            let (_, scale) = centered(own, room(most.h));
            let high = (own.h * scale).round();
            let (content, _) = centered(own, room(high));
            let is_too_large = self.resizable && scale < 1.0;
            return Place {
                content,
                scale,
                asks: is_too_large.then_some(most),
                ..sheet(high, 0.0)
            };
        }
        // What was measured has the safe area in it already.
        let wants = match self.own_height() {
            Some(fit) => fit,
            None if self.waits_for_fit() => f64::INFINITY,
            None => on.natural.h + if fills { space.covered() } else { 0.0 },
        };
        let (high, half) = match self.has_detents {
            true => {
                let half = (all.h / 2.0 - head - foot).round().clamp(1.0, most.h);
                (most.h, most.h - half)
            }
            false => (wants.min(most.h).max(1.0), 0.0),
        };
        let sheet = sheet(high, half);
        let size = Size {
            w: all.w,
            h: high - sheet.lower,
        };
        Place {
            content: Area {
                at: Point { x: 0.0, y: head },
                size,
            },
            scale: 1.0,
            safe: fills.then_some((0.0, space.covered())),
            asks: Some(size),
            ..sheet
        }
    }

    /// There is a row with the title on a phone, or a title bar elsewhere.
    pub fn says_title(&self) -> bool {
        match &self.phone {
            Some(on) => on.place.row.is_some(),
            None => self.title_bar() > 0.0,
        }
    }

    /// The menus of the app are behind a button in the row with the title. Apps with a toolbar have one there.
    pub fn has_row_button(&self) -> bool {
        let row = self.phone.as_ref().map(|on| on.place);
        row.is_some_and(|place| place.row.is_some() && place.kind == Kind::Page)
    }

    /// Whether what is behind a sheet waits for it
    fn covers_host(&self) -> bool {
        let Some(on) = &self.phone else {
            return false;
        };
        let is_high = on.place.height() - on.place.lower > on.place.screen * SMALL;
        self.modal || self.wants_sheet || self.is_question() || is_high
    }

    /// The parts of the frame that depend on what a window is on a phone
    pub fn phone_parts(&self) -> Vec<&'static str> {
        let Some(on) = &self.phone else {
            return Vec::new();
        };
        let mut parts = vec![DIM_PART];
        parts.extend(on.place.row.map(|_| ROW_PART));
        parts.extend(on.is_pulled().then_some(GRIP_PART));
        parts
    }

    /// What is above it with a phone, such as while it fills the screen
    fn phone_order(&self, on: &OnPhone) -> Prop {
        let order = match self.is_alone() {
            true => ALONE + self.order % 1000,
            false => self.order + on.raise,
        };
        val("order", order.to_string())
    }

    /// It is only there for the order, as the frame has a place of its own.
    fn phone_wrap(&self, on: &OnPhone) -> [Prop; 3] {
        let class = "absolute left-0 top-0 w-full h-full pointer-events-none";
        let device = val("device", on.place.device);
        [val("class", class), self.phone_order(on), device]
    }

    fn phone_root(&self, on: &OnPhone) -> Vec<Prop> {
        let is_sheet = on.is_sheet();
        let is_lifted = is_sheet || self.shift.is_lifted;
        let look = match (is_sheet, is_lifted) {
            (true, _) if on.place.is_middle => "rounded-window skin-sheet".to_owned(),
            // The grip and what is below the home bar aren’t part of the content.
            (true, _) => "bg-surface rounded-t-window skin-sheet".to_owned(),
            (_, true) => format!("rounded-window {}", window_skin(self.active)),
            _ => window_skin(self.active).to_owned(),
        };
        // The content of these is only a part of the screen.
        let is_filled = self.knows_covered() && on.place.sides == (0.0, 0.0);
        let look = match is_sheet || is_filled {
            true => look,
            false => format!("bg-surface {look}"),
        };
        let shown = if self.is_gone { "hidden" } else { "" };
        let shadow = match (is_sheet, is_lifted) {
            (true, _) if on.place.is_middle => "0 10px 30px rgba(0,0,0,0.5)",
            (true, _) => "0 -4px 24px rgba(0,0,0,0.25)",
            (_, true) => "0 10px 30px rgba(0,0,0,0.5)",
            _ => "none",
        };
        // Those that are only for a sheet hear what nothing in it does anything with.
        let events = match (on.is_pulled(), on.hears_scroll) {
            (true, true) => {
                "pointerdown capture, keydown capture, scroll capture, pointermove, pointerup, lostpointercapture"
            }
            (true, false) => {
                "pointerdown capture, keydown capture, pointermove, pointerup, lostpointercapture"
            }
            _ => "pointerdown capture, keydown capture",
        };
        let clips = if is_lifted { "true" } else { "false" };
        let mut root = vec![
            val("class", format!("absolute {shown} overflow-clip {look}")),
            val("events", events),
            val("box-shadow", shadow),
            val("clip-corners", clips),
            val("device", on.place.device),
            self.matte(),
        ];
        root.extend(self.accent_prop());
        root.extend(self.waits());
        root.extend(on.place.frame.props());
        match self.is_wrapped() {
            true => root.push(val("pointer-events", "auto")),
            false => root.push(self.phone_order(on)),
        }
        root.extend(self.shift.props());
        if is_sheet && on.place.glides {
            let firm = FIRM.name();
            let moves = format!("{}, top {firm}, height {firm}", self.shift.transition());
            root.retain(|p| p.key() != "transition");
            root.push(val("transition", moves));
        }
        if on.place.is_middle {
            root.extend(["enter", "exit"].map(|name| val(name, "opacity-0 scale-95")));
        } else if is_sheet {
            let out = format!("translate-y-[{:.1}]", on.place.height());
            root.extend([val("enter", out.clone()), val("exit", out)]);
        } else if let Some(shift) = on.exit {
            root.push(Origin::exit_to(shift));
        }
        root
    }

    /// The content, and the view around it, if there is one
    fn phone_content(&self, on: &OnPhone) -> (Option<Vec<Prop>>, Vec<Prop>) {
        let mut area = on.place.content;
        let mask = self.has_mask().then(|| {
            let mut mask = vec![val("class", "absolute")];
            mask.extend(area.props());
            area.at = Point::default();
            mask
        });
        let mut content = vec![val("class", "absolute @window")];
        content.extend(area.props());
        if on.place.scale < 1.0 {
            content.push(val("scale", format!("{:.4}", on.place.scale)));
        }
        let events = match (on.is_pulled(), self.fits()) {
            (true, true) => "pointerdown,scroll,fit",
            (true, false) => "pointerdown,scroll",
            (false, true) => "fit",
            (false, false) => "",
        };
        content.extend((!events.is_empty()).then(|| val("events", events)));
        content.extend(self.phone_covered(on));
        let moves = on.place.safe.filter(|_| on.place.glides);
        content.extend(moves.map(|_| val("transition", format!("safe-area {}", FIRM.name()))));
        (mask, content)
    }

    fn phone_covered(&self, on: &OnPhone) -> impl Iterator<Item = Prop> + use<> {
        let covered = on.place.safe.map(|(top, bottom)| Covered {
            top,
            bottom,
            ..Covered::default()
        });
        covered.into_iter().flat_map(|covered| covered.props())
    }

    fn phone_dim(&self, on: &OnPhone) -> [Prop; 5] {
        let is_there = on.dim > 0.0;
        let moves = match on.dims_at_once {
            true => "none",
            false => "opacity 250ms ease-out",
        };
        [
            val("class", "absolute left-0 top-0 w-full h-full bg-black"),
            val("opacity", format!("{:.3}", on.dim)),
            val("pointer-events", if is_there { "auto" } else { "none" }),
            val("events", "pointerdown,click"),
            val("transition", moves),
        ]
    }

    /// All of its frame, around the content
    pub fn draw_on_phone<W: Write>(&self, em: &mut Emitter<W>, is_answer: bool) -> io::Result<()> {
        let Some(on) = &self.phone else {
            return Ok(());
        };
        if !self.is_wrapped() {
            return self.draw_page(em, on, is_answer);
        }
        let wrap = format!("{}-wrap", self.prefix);
        em.upsert_with("view", &wrap, &self.phone_wrap(on), |em| {
            self.draw_page(em, on, is_answer)
        })
    }

    fn draw_page<W: Write>(
        &self,
        em: &mut Emitter<W>,
        on: &OnPhone,
        is_answer: bool,
    ) -> io::Result<()> {
        let part = |name: &str| format!("{}-{name}", self.prefix);
        let (mask, content) = self.phone_content(on);
        em.upsert_with("view", &part("root"), &self.phone_root(on), |em| {
            match mask {
                Some(mask) => em.upsert_with("view", &part("mask"), &mask, |em| {
                    self.put_content(em, &content, is_answer)
                })?,
                None => self.put_content(em, &content, is_answer)?,
            }
            if let Some(top) = on.place.row {
                self.draw_row(em, on, top)?;
            }
            if on.is_pulled() {
                self.draw_grip(em)?;
            }
            let mut dim = self.phone_dim(on).to_vec();
            dim.push(val("order", "3"));
            em.upsert("view", &part(DIM_PART), &dim)
        })
    }

    /// The row with the title, and a button for the menus, or to close a dialog
    fn draw_row<W: Write>(&self, em: &mut Emitter<W>, on: &OnPhone, top: f64) -> io::Result<()> {
        let part = |name: &str| format!("{}-{name}", self.prefix);
        // It doesn't cover the buttons, and is in the middle nevertheless.
        let row = [
            val(
                "class",
                "absolute flex-row items-center justify-center px-12",
            ),
            length("left", on.place.sides.0),
            length("right", on.place.sides.1),
            length("top", top),
            length("height", ROW),
            val("order", "1"),
            val("events", "pointerdown"),
        ];
        em.upsert_with("view", &part(ROW_PART), &row, |em| {
            let clip = [val("class", "min-w-0 overflow-hidden pointer-events-none")];
            em.upsert_with("view", &part("rowclip"), &clip, |em| {
                let title = [
                    val("content", self.bar_title()),
                    val("class", "text-base font-semibold text-fg whitespace-nowrap"),
                ];
                em.upsert("text", &part("rowtitle"), &title)
            })?;
            match on.is_sheet() {
                true => self.draw_row_sign(em, "rowclose", "sf:xmark fd:window-close"),
                false => self.draw_row_menus(em),
            }
        })
    }

    fn draw_row_menus<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        self.draw_row_sign(em, MENUS_BUTTON, "sf:line.3.horizontal fd:open-menu")
    }

    /// A button at the end of the row, as large as a finger
    fn draw_row_sign<W: Write>(
        &self,
        em: &mut Emitter<W>,
        name: &str,
        icon: &str,
    ) -> io::Result<()> {
        let id = format!("{}-{name}", self.prefix);
        let open = match self.open_title {
            Some(_) => " skin-menu-bar-item-active",
            None => "",
        };
        let class = format!(
            "absolute end-1 top-0 w-11 h-11 items-center justify-center pointer-events-auto \
             skin-menu-bar-item{open}"
        );
        let props = [val("class", class), val("events", "pointerdown,click")];
        em.upsert_with("view", &id, &props, |em| {
            let icon = [
                val("name", icon),
                val("size", "20"),
                val("class", "w-5 h-5 shrink-0 pointer-events-none"),
            ];
            em.upsert("icon", &format!("{id}icon"), &icon)
        })
    }

    /// Show whether the menus are open.
    pub fn draw_row_button<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        if !self.has_row_button() {
            return Ok(());
        }
        let none: [Prop; 0] = [];
        let row = format!("{}-{ROW_PART}", self.prefix);
        em.patch_with("view", &row, &none, |em| self.draw_row_menus(em))
    }

    fn draw_grip<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        let part = |name: &str| format!("{}-{name}", self.prefix);
        let grip = [
            val(
                "class",
                "absolute left-0 top-0 w-full flex-row items-center justify-center",
            ),
            length("height", GRIP),
            val("order", "2"),
            val("events", "pointerdown"),
            val("touch-action", "none"),
        ];
        em.upsert_with("view", &part(GRIP_PART), &grip, |em| {
            let class = "w-9 h-[5px] rounded-full bg-fg/25 pointer-events-none";
            em.upsert("view", &part("grippill"), &[val("class", class)])
        })
    }

    /// Where it is now, and what depends on that
    pub fn write_on_phone<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        let Some(on) = &self.phone else {
            return Ok(());
        };
        let part = |name: &str| format!("{}-{name}", self.prefix);
        if self.is_wrapped() {
            em.patch("view", &part("wrap"), &self.phone_wrap(on))?;
        }
        let mut root = self.phone_root(on);
        // It only counts when the sheet is new.
        root.retain(|p| p.key() != "enter");
        if !root.iter().any(|p| p.key() == "exit") {
            root.push(Prop::remove("exit"));
        }
        em.patch("view", &part("root"), &root)?;
        em.patch("view", &part(DIM_PART), &self.phone_dim(on))
    }

    /// Forget what only made sense where it was until now, such as that it is on its way to another size.
    pub fn settle(&mut self) {
        (self.growth, self.limit, self.morph, self.pace) = (None, None, None, None);
        (self.arrival, self.gone_at, self.comes_at) = (None, None, None);
        (self.settles, self.tall) = (None, None);
        (self.dragged, self.dropped, self.flashes) = (None, None, None);
        (self.is_grabbed, self.resizing, self.is_torn) = (false, false, false);
        (self.in_dock, self.dock_at, self.follows) = (false, None, false);
        (self.in_overview, self.raises_on_click) = (false, false);
        (self.is_gone, self.has_faded, self.below) = (false, false, None);
        (self.usage, self.shift) = (Use::default(), Shift::default());
    }
}

impl Daemon {
    /// How high the bar at the bottom is, with which one goes home. The phone itself has one if there is only one app.
    pub fn home_height(&self) -> f64 {
        match self.alone.is_some() {
            true => self.covered_in_host(2),
            false => HOME,
        }
    }

    /// What covers the screen of the phone that a space is on
    pub fn phone_space(&self, here: u64) -> Space {
        let most = |side: usize, is_keyboard: bool| {
            let panels = self.reserved.iter();
            let panels = panels.filter(|r| r.is_keyboard == is_keyboard && self.is_beside(r, here));
            panels.map(|r| r.sides[side]).fold(0.0, f64::max)
        };
        // A dock isn't there on a phone.
        let beside = |side: usize| {
            let panels = self.reserved.iter();
            let panels = panels.filter(|r| r.is_safe && self.is_beside(r, here));
            panels.map(|r| r.sides[side]).fold(0.0, f64::max)
        };
        let device = byo::screens::device(&self.display(here).device);
        Space {
            screen: self.screen(here),
            device: device.unwrap_or("phone"),
            top: most(1, false).max(self.below_camera(here)),
            bottom: most(3, false).max(self.home_height()),
            keyboard: most(3, true),
            is_pulled: self
                .reserved
                .iter()
                .any(|r| r.is_pulled && self.is_beside(r, here)),
            sides: (
                beside(0).max(self.covered_in_host(3)),
                beside(2).max(self.covered_in_host(1)),
            ),
        }
    }

    /// The window that this one is a sheet of
    fn host_of(&self, id: &str) -> Option<String> {
        let window = &self.windows[id];
        // Apps could make a circle.
        let is_fine = |p: &&String| self.windows.contains_key(*p) && !self.is_in(p, id);
        if let Some(parent) = window.parent.as_ref().filter(is_fine) {
            return Some(parent.clone());
        }
        // A question of an app about nothing special belongs to what one sees of that app.
        if !window.is_question() {
            return None;
        }
        let old = window.phone.as_ref().and_then(|on| on.host.clone());
        if let Some(old) = old.filter(|old| self.windows.contains_key(old)) {
            return Some(old);
        }
        let client = id.split(':').next();
        let stage = self.stage_of(id).map(|s| &self.stages[s]);
        let pages = stage.into_iter().flat_map(|stage| stage.pages.iter().rev());
        let mut its = pages.filter(|p| *p != id && p.split(':').next() == client);
        its.next().cloned()
    }

    /// The page that a sheet belongs to in the end, or the page itself
    pub fn page_of(&self, id: &str) -> String {
        let mut id = id;
        // They can't make a circle, but this has to end in any case.
        for _ in 0..16 {
            let on = self.windows.get(id).and_then(|w| w.phone.as_ref());
            match on.and_then(|on| on.host.as_deref()) {
                Some(host) => id = host,
                None => break,
            }
        }
        id.to_owned()
    }

    /// The sheet in front of a window that this one waits for, or that hides most of it
    pub fn sheet_on(&self, id: &str) -> Option<&String> {
        self.stack.iter().rev().find(|w| {
            let window = &self.windows[*w];
            let on = window.phone.as_ref();
            on.is_some_and(|on| on.host.as_deref() == Some(id)) && window.covers_host()
        })
    }

    /// Find out where a window belongs. Returns whether that is somewhere else than before.
    pub fn find_place(&mut self, id: &str) -> bool {
        let (host, space) = (self.host_of(id), self.phone_space(self.windows[id].space));
        let Some(window) = self.windows.get_mut(id) else {
            return false;
        };
        let Some(mut on) = window.phone.take() else {
            return false;
        };
        let kind = match host.is_some() || window.is_question() {
            true => Kind::Sheet,
            false => Kind::Page,
        };
        let mut place = window.place_on_phone(&on, kind, host.is_none(), &space);
        place.keyboard = space.keyboard;
        let is_new = on.place == Place::default();
        let has_moved = on.place.keyboard != place.keyboard && !is_new;
        place.glides = (has_moved || on.place.glides) && !space.is_pulled;
        let is_other = on.place != place || on.host != host;
        (on.place, on.host) = (place, host);
        window.phone = Some(on);
        is_other
    }

    /// Put a window where it belongs, if it isn't there.
    pub fn lay_out(&mut self, id: &str) -> io::Result<()> {
        let old = self.windows[id].phone_parts();
        if !self.find_place(id) {
            return Ok(());
        }
        self.draw_instead(id, &old)?;
        self.configure_on_phone(id)
    }

    /// Draw a window again. `old` are the parts that it had, of which it may not need all.
    pub fn draw_instead(&mut self, id: &str, old: &[&'static str]) -> io::Result<()> {
        let window = &self.windows[id];
        let new = window.phone_parts();
        Emitter::new(&mut self.out).frame(|em| {
            for name in old.iter().filter(|name| !new.contains(name)) {
                em.destroy("view", &format!("{}-{name}", window.prefix))?;
            }
            window.draw_again(em)
        })
    }

    /// Something else covers the screen of a phone, or it has another size.
    pub fn lay_out_all(&mut self) -> io::Result<()> {
        for id in self.stack.clone() {
            if self.windows[&id].phone.is_some() {
                self.lay_out(&id)?;
            }
        }
        self.aim();
        Ok(())
    }

    /// Tell the app what its window is like on a phone, if that is anything new, and which size it should have.
    pub fn configure_on_phone(&mut self, id: &str) -> io::Result<()> {
        if !self.knows_screen() {
            return Ok(());
        }
        let direction = self.direction();
        let Some(window) = self.windows.get_mut(id) else {
            return Ok(());
        };
        let Some(on) = window.phone.as_ref() else {
            return Ok(());
        };
        let place = on.place;
        // It doesn't have to know a height that is only there until the right one is known.
        let wanted = place.asks.filter(|_| !window.waits_for_fit());
        let is_answered = wanted.is_none_or(|size| size == window.size);
        let asks = wanted.filter(|size| !is_answered && on.told != Some(*size));
        let number = |name, v: f64| val(name, format!("{v}"));
        let mut props = vec![
            number("max-width", place.most.w),
            number("max-height", place.most.h),
            number("x", place.frame.at.x + place.content.at.x),
            number("y", place.frame.at.y + place.content.at.y),
            val("radius", "0"),
            val("mode", on.mode_name()),
        ];
        if window.own == Decorations::Overlay {
            let none = Covered::default();
            let covered: Vec<Prop> = window.phone_covered(on).collect();
            match covered.is_empty() {
                true => props.extend(none.props()),
                false => props.extend(covered),
            }
        }
        props.extend(window.active.then(|| flag("active")));
        props.extend(on.is_sheet().then(|| flag("sheet")));
        props.push(val("device", place.device));
        props.extend(direction);
        if asks.is_none() && on.heard == props {
            return Ok(());
        }
        if let Some(on) = window.phone.as_mut() {
            on.heard.clone_from(&props);
            on.told = wanted;
        }
        if let Some(Size { w, h }) = asks {
            props.extend([number("width", w.max(1.0)), number("height", h.max(1.0))]);
        }
        self.emit("configure", id, &props)
    }

    /// An app has made a window, or changed it.
    pub fn expand_on_phone(
        &mut self,
        seq: u64,
        id: &str,
        old_size: Size,
        (is_new, was_restored): (bool, bool),
    ) -> io::Result<()> {
        if is_new {
            self.begin_on_phone(id, was_restored);
        }
        let window = self.windows.get_mut(id).expect("just added");
        let size = window.size;
        if let Some(on) = window.phone.as_mut().filter(|_| size != old_size)
            && !is_new
            && on.told != Some(size)
        {
            // That isn't what it was asked for, so it is what the app wants.
            (on.natural, on.told) = (size, None);
        }
        self.read_icon(id);
        self.bars.is_old = true;
        let is_question = self.windows[id].is_question();
        if is_new && !was_restored && (is_question || self.host_of(id).is_some()) {
            self.expect_fit(id, Instant::now());
        }
        self.find_place(id);
        let window = self.windows.get_mut(id).expect("just added");
        if window
            .phone
            .as_ref()
            .is_some_and(|on| on.place.kind == Kind::Page)
        {
            window.settles = None;
        }
        self.sync_pages();
        if is_new && !was_restored {
            self.open_page(id, Instant::now());
        }
        let window = &self.windows[id];
        Emitter::new(&mut self.out).frame(|em| em.expanded_with(seq, |em| window.expand(em)))?;
        if is_new {
            // Some may have waited for the window that they belong to.
            self.lay_out_all()?;
        }
        self.configure_on_phone(id)?;
        if !is_new {
            return Ok(());
        }
        self.save(id)?;
        if was_restored {
            return self.restack();
        }
        // Its dialogs may have been there first.
        let is_dialog = |w: &&String| *w != id && self.is_in(w, id);
        match self.stack.iter().rev().find(is_dialog).cloned() {
            Some(dialog) => {
                self.raise(id)?;
                self.activate(&dialog, "")
            }
            None => self.activate(id, ""),
        }
    }

    /// A window is there for the first time, or again after a crash.
    fn begin_on_phone(&mut self, id: &str, was_restored: bool) {
        let density = self.density;
        let window = self.windows.get_mut(id).expect("just added");
        let desk = window.desk.take().unwrap_or(window.size);
        window.phone = Some(OnPhone::new(desk, !was_restored, density));
        window.is_gone = false;
        if was_restored {
            // Those that come back get into their old order.
            let windows = &self.windows;
            self.stack.sort_by_key(|w| windows[w].order);
        }
    }

    /// A window is closed. `window` is what is left of it.
    pub fn destroy_on_phone(&mut self, id: &str, window: Window) -> io::Result<()> {
        self.forget_zoom(id);
        self.prefixes.remove(&window.prefix);
        self.stack.retain(|w| w != id);
        self.forget_drag(id);
        let state = format!("{}-state", window.prefix);
        Emitter::new(&mut self.out).frame(|em| em.destroy("state", &state))?;
        let stage = self.stage_on(window.space);
        if let Some(s) = stage {
            self.close_page(s, id);
        }
        self.sync_pages();
        self.lay_out_all()?;
        self.sync_pages();
        self.restack()?;
        let Some(s) = stage.filter(|_| window.active) else {
            return Ok(());
        };
        let host = window.phone.and_then(|on| on.host);
        match host.filter(|host| self.windows.contains_key(host)) {
            // One may be somewhere else by now.
            Some(host) if self.shows_page(&self.page_of(&host)) => {
                self.activate(&host, &window.seat)
            }
            _ => self.activate_shown(s, &window.seat),
        }
    }

    /// `.activate` and so on. What has to do with places on a desktop does nothing.
    pub fn message_on_phone(&mut self, kind: &str, id: &str, seat: &str) -> io::Result<()> {
        match kind {
            "fullscreen" => self.fill_phone(id, true),
            "unfullscreen" => self.fill_phone(id, false),
            "minimize" if self.shows_page(&self.page_of(id)) => self.leave_page(id, seat),
            "show-menu" => self.open_first_menu(id, seat).map(|_| ()),
            "activate" => self.activate(id, seat),
            "close" => self.emit("close", id, &[]),
            _ => Ok(()),
        }
    }

    /// Go home from a window.
    pub fn leave_page(&mut self, id: &str, seat: &str) -> io::Result<()> {
        if self.alone.is_some() {
            return self.minimize_native(id);
        }
        match self.stage_of(id) {
            Some(s) => self.go_home(s, seat),
            None => Ok(()),
        }
    }

    /// Have a window cover the status bar as well, or not.
    pub fn fill_phone(&mut self, id: &str, is_full: bool) -> io::Result<()> {
        let window = self.windows.get_mut(id);
        if let Some(on) = window.and_then(|w| w.phone.as_mut()) {
            on.is_full = is_full && !on.is_sheet();
        }
        self.lay_out(id)?;
        self.configure_on_phone(id)
    }

    /// Show a window, or what it waits for, and ask its app to take the focus.
    pub fn activate_on_phone(&mut self, id: &str, seat: &str) -> io::Result<()> {
        // That was on a desktop next to it.
        self.close_overview()?;
        let group = self.group(id);
        let mut hidden = self.stack.clone();
        // They are used, so they are also there again on the desktop.
        hidden.retain(|w| self.windows[w].minimized && self.is_in(w, &group));
        for w in &hidden {
            self.windows.get_mut(w).expect("it is there").minimized = false;
            self.save(w)?;
        }
        let id = self.waits_for(id);
        // A question that belongs to nothing special is in front of the page nevertheless.
        let sheet = self.sheet_on(&id).cloned();
        let id = sheet
            .filter(|s| self.windows[s].is_question())
            .unwrap_or(id);
        let id = id.as_str();
        let space = self.windows[id].space;
        if self.spaces.current != space {
            self.spaces.show(space);
        }
        if let Some(on) = self.windows.get_mut(id).and_then(|w| w.phone.as_mut()) {
            on.closing = None;
        }
        self.used_by(id, seat);
        self.raise(id)?;
        // One can go on seeing the home screen behind a question.
        if !self.windows[id].is_alone() {
            let page = self.page_of(id);
            self.go_to_page(&page, Instant::now());
        }
        let seat = (!seat.is_empty()).then(|| val("seat", seat));
        self.emit("activate", id, &seat.into_iter().collect::<Vec<_>>())
    }

    /// Give the focus to what one sees on this phone, or to nobody.
    pub fn activate_shown(&mut self, s: usize, seat: &str) -> io::Result<()> {
        let stage = &self.stages[s];
        let has_cards = stage.view == View::Cards;
        let page = stage.current.clone().filter(|_| stage.view == View::Page);
        if let Some(page) = page {
            let mut top = self.stack.iter().rev();
            let top = top.find(|w| self.page_of(w) == page).cloned();
            return self.activate(&top.unwrap_or(page), seat);
        }
        let mut active = self.stack.iter().filter(|w| self.windows[*w].active);
        if active.any(|w| self.stage_of(w) != Some(s)) {
            // Someone goes on using the desktop next to it.
            return Ok(());
        }
        self.deactivate()?;
        if seat.is_empty() || has_cards || self.alone.is_some() {
            return Ok(());
        }
        // Or else someone would go on typing into what they don't see any more.
        Emitter::new(&mut self.out).frame(|em| em.message("focus", "screen", &[val("seat", seat)]))
    }

    /// How dark a window is as something is in front of it, from 0 to 1, and whether a finger decides that now
    pub fn covered_part(&self, id: &str) -> (f64, bool) {
        let sheet = self.sheet_on(id).and_then(|w| self.windows.get(w));
        let Some(on) = sheet.and_then(|w| w.phone.as_ref()) else {
            return (0.0, false);
        };
        let way = (on.place.height() - on.place.lower).max(1.0);
        let part = 1.0 - (on.y() - on.place.lower) / way;
        (part.clamp(0.0, 1.0), on.held.is_some())
    }

    /// Whether a question in the middle of the screen is what covers it, which leaves it where it is
    pub fn waits_behind(&self, id: &str) -> bool {
        let sheet = self.sheet_on(id).and_then(|w| self.windows.get(w));
        sheet.is_some_and(|w| w.phone.as_ref().is_some_and(|on| on.place.is_middle))
    }

    /// Draw a window where `shift` says, in front of what has covered it this far. Returns whether anything is new.
    pub fn shift_window(&mut self, id: &str, shift: Shift, exit: Option<Shift>, dim: f64) -> bool {
        let is_direct = self.covered_part(id).1;
        let page = self.page_of(id);
        let is_shown = self.shows_page(&page);
        let is_full = self.windows.get(&page).and_then(|w| w.phone.as_ref());
        let raise = match is_shown && is_full.is_some_and(|on| on.is_full) {
            true => ABOVE_ALL,
            false => 0,
        };
        let Some(window) = self.windows.get_mut(id) else {
            return false;
        };
        let Some(on) = window.phone.as_mut() else {
            return false;
        };
        let new = (shift, exit, dim, is_direct, raise);
        let old = (window.shift, on.exit, on.dim, on.dims_at_once, on.raise);
        (window.shift, on.exit, on.dim) = (shift, exit, dim);
        (on.dims_at_once, on.raise) = (is_direct, raise);
        old != new
    }

    /// Whatever people do on a desktop has ended.
    pub fn leave_desktop(&mut self) -> io::Result<()> {
        for seat in self.drags.keys().cloned().collect::<Vec<_>>() {
            self.end_snap(&seat)?;
        }
        self.drags.clear();
        self.end_flights()?;
        self.close_app_menu()?;
        if self.overview.is_some() {
            self.close_overview()?;
        }
        if self.back_fades.take().is_some() {
            self.fade_back()?;
        }
        self.end_swipe();
        (self.peek, self.thrown, self.handles_rest) = (None, None, None);
        Ok(())
    }

    /// Put a window where it was on the desktop, or somewhere if it has never been there. `old` are the parts that it had
    /// on the phone.
    pub fn put_back(&mut self, id: &str, old: &[&'static str]) -> io::Result<()> {
        let space = self.windows[id].space;
        let (whole, free) = (self.whole(space), self.free(space));
        let window = self.windows.get_mut(id).expect("it is there");
        let is_known = self.size.w > 0.0 && window.size.w > 0.0;
        let is_flexible = window.resizable;
        self.use_fit(id);
        let window = self.windows.get_mut(id).expect("it is there");
        let size = if window.is_sheet() {
            let size = self.hang(id);
            self.windows.get_mut(id).expect("it is there").limit = size;
            size
        } else if window.is_box() {
            self.center(id)
        } else if window.mode != Mode::Floating {
            window.arrange(whole, free)
        } else if !is_known {
            None
        } else if window.is_placed {
            self.fit(id)
        } else {
            self.place(id)
        };
        self.read_icon(id);
        let window = self.windows.get_mut(id).expect("it is there");
        window.shown_at = window.at;
        Emitter::new(&mut self.out).frame(|em| {
            for name in old {
                em.destroy("view", &format!("{}-{name}", window.prefix))?;
            }
            window.draw_again(em)
        })?;
        self.save(id)?;
        let window = &self.windows[id];
        if window.own_height().is_some() && window.mode == Mode::Floating {
            return self.tell_fitted(id, size);
        }
        let desk = is_flexible.then_some(window.size);
        self.configure(id, size.or(desk))
    }

    /// What people do with windows on a phone. Returns whether it was handled. The bar and the cards had their turn.
    pub fn phone_event(
        &mut self,
        kind: &EventKind,
        part: &str,
        props: &[Prop],
    ) -> io::Result<bool> {
        if let Some(handled) = self.title_event(kind, part, props)? {
            return Ok(handled);
        }
        let Some((prefix, part)) = self.split(part) else {
            return Ok(false);
        };
        let Some(id) = self.prefixes.get(prefix).cloned() else {
            return Ok(false);
        };
        let part = part.to_owned();
        let seat = prop(props, "seat").unwrap_or_default();
        if let Some(handled) = self.title_pressed(kind, &id, &part, props)? {
            return Ok(handled);
        }
        if let Some(handled) = self.sheet_event(kind, &id, &part, props)? {
            return Ok(handled);
        }
        match (kind, part.as_str()) {
            (EventKind::PointerDown, "root") => {
                // Whatever is below the finger gets it, too.
                self.used_by(&id, seat);
                self.use_page(&id);
                if !self.windows[&id].active && self.waits_for(&id) == id {
                    self.raise(&id)?;
                }
                Ok(false)
            }
            (EventKind::KeyDown, "root") => self.key(&id, seat, props),
            (EventKind::Click, "rowclose") => {
                self.emit("close", &id, &[])?;
                Ok(true)
            }
            (EventKind::Click, DIM_PART) => {
                self.leave_sheet(&id)?;
                Ok(true)
            }
            (_, DIM_PART | "rowclose" | ROW_PART) => Ok(true),
            _ => Ok(false),
        }
    }

    /// Someone has touched what is behind a sheet, which is like Cancel, unless it has to be answered.
    fn leave_sheet(&mut self, id: &str) -> io::Result<()> {
        let sheet = self.sheet_on(id).cloned();
        let sheet = sheet.filter(|s| !self.windows[s].modal && self.windows[s].can_be_left());
        match sheet {
            Some(sheet) => self.emit("close", &sheet, &[]),
            None => Ok(()),
        }
    }
}

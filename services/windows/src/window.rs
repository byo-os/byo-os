//! A window: where it is, how large it should be, and its frame.

use std::io::{self, Write};
use std::time::{Duration, Instant};

use byo::byo_write;
use byo::emitter::Emitter;
use byo::protocol::Prop;
use byo_kit::app_menu::Titles;
use byo_kit::localized::second::{self, Kind};
use byo_kit::tr;

pub use byo_kit::motion::Point;

use crate::alone::Own;
use crate::controls::Opening;
use crate::controls::{Corners, Look, Sheets, Toolbars, Use};
use crate::edges::Pull;
use crate::flights::Pace;
use crate::growth::Growth;
use crate::menubar::Which;
use crate::morph::Morph;
use crate::origin::Origin;
use crate::phone::OnPhone;
use crate::proxy::Document;
use crate::pushed::Room;
use crate::remote::Remote;
use crate::screens::Return;
use crate::shrunk::Shrunk;
use crate::tiles::Tile;
use crate::views::Shift;
use crate::{flag, number, prop};

/// Height of the title bar, if a theme doesn't say anything else
pub const BAR: f64 = 36.0;
/// How far from the edge a window can be grabbed to resize it.
const GRIP: f64 = 6.0;
/// How long the corners of a frame are that is there to move the window
const CORNER: f64 = 20.0;
/// No window gets smaller than this by dragging.
const MIN_SIZE: Size = Size { w: 120.0, h: 60.0 };

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Size {
    pub w: f64,
    pub h: f64,
}

/// The part of the screen that panels leave for windows.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Area {
    pub at: Point,
    pub size: Size,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Floating,
    Maximized,
    Fullscreen,
    /// A part of the screen, such as one half
    Tile(Tile),
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Floating => "floating",
            Self::Maximized => "maximized",
            Self::Fullscreen => "fullscreen",
            Self::Tile(tile) => tile.name(),
        }
    }

    fn parse(name: &str) -> Self {
        match name {
            "maximized" => Self::Maximized,
            "fullscreen" => Self::Fullscreen,
            _ => Tile::parse(name).map_or(Self::Floating, Self::Tile),
        }
    }

    /// What a window fills in it, unless it can be anywhere. `whole` is all that the full screen gets.
    pub fn area(self, whole: Area, free: Area) -> Option<Area> {
        Some(match self {
            Self::Floating => return None,
            Self::Maximized => free,
            Self::Tile(tile) => tile.within(free),
            Self::Fullscreen => whole,
        })
    }
}

/// The order of windows in the dock, also while it covers one in the full screen. What it draws over
/// them has 653000.
const IN_DOCK: i64 = 651_000;

/// How much of the width of a window has to be on the screen.
const REACHABLE: f64 = 80.0;

/// How long an app can take to draw the size that its window was dragged to.
const LAST_SIZE: Duration = Duration::from_secs(1);

/// Which edges are being dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Edges {
    pub left: bool,
    pub right: bool,
    pub top: bool,
    pub bottom: bool,
}

impl Edges {
    /// From a name such as `top-left` or `topleft`.
    pub fn parse(name: &str) -> Self {
        let has = |edge| name.contains(edge);
        Self {
            left: has("left"),
            right: has("right"),
            top: has("top"),
            bottom: has("bottom"),
        }
    }

    pub fn is_corner(self) -> bool {
        (self.left || self.right) && (self.top || self.bottom)
    }
}

/// The parts of the frame that resize, with the mouse cursor over them. There is no dash in
/// them, as `top-left` could also be the left of a window whose ID ends with `-top`.
const GRIPS: [(&str, &str); 8] = [
    ("top", "ns-resize"),
    ("bottom", "ns-resize"),
    ("left", "ew-resize"),
    ("right", "ew-resize"),
    ("topleft", "nwse-resize"),
    ("topright", "nesw-resize"),
    ("bottomleft", "nesw-resize"),
    ("bottomright", "nwse-resize"),
];

/// What can be at the corners of a frame: a name, the sides that it is at, and whether it is level
const MARKS: [(&str, &str, &str, bool); 8] = [
    ("marktopleft", "left", "top", false),
    ("marklefttop", "left", "top", true),
    ("marktopright", "right", "top", false),
    ("markrighttop", "right", "top", true),
    ("markbottomleft", "left", "bottom", false),
    ("markleftbottom", "left", "bottom", true),
    ("markbottomright", "right", "bottom", false),
    ("markrightbottom", "right", "bottom", true),
];
/// How high the part of the frame below a window has to be for words in it
const LEAST_FOR_LABELS: f64 = 13.0;
/// How long they are if they are bars
const ARM: f64 = 12.0;

/// Lines at the edge that are a single pixel of the screen, as on macOS. The outer one is dark,
/// and the inner one light, so that windows stand out from each other in any color.
const OUTER: &str = "hairline rgba(0,0,0,0.8)";
const SOFT: &str = "hairline rgba(0,0,0,0.25)";
const INNER: &str = "inset hairline rgba(255,255,255,0.06)";

/// Who draws the frame
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decorations {
    /// There is a title bar above the content.
    Bar,
    /// The buttons are on top of the content, which knows where they are.
    Overlay,
    /// The app does it itself.
    None,
    /// It hangs below the title bar or toolbar of its parent, and is a part of that.
    Sheet,
    /// A dialog that a theme wants in a box: there is only a frame around it, and people can't move it.
    Box,
}

/// How much space there is next to a sheet and below it, for its shadow. Above it, it is cut off, so
/// that it comes out of what it hangs below.
const SHEET_SIDE: f64 = 40.0;
const SHEET_BELOW: f64 = 50.0;

/// How high the title bars are that apps draw themselves, if they don't say where our buttons go
const OWN_BAR: f64 = 40.0;

/// What a window without our frame looks like.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    /// The app draws its own shadow.
    Own,
    Rect,
    /// That of what is drawn.
    Alpha,
}

pub struct Window {
    /// The start of the IDs of all parts of its frame.
    pub prefix: String,
    pub title: String,
    /// The file that is shown in it, or nothing
    pub path: String,
    pub app: String,
    /// The process that it belongs to, if the orchestrator doesn't know it
    pub pid: Option<u32>,
    /// An image, if the app isn't known by one
    pub icon: Option<String>,
    /// The one in the title bar, if the look has any there
    pub app_icon: Option<String>,
    /// The accent color that the app wants for this one, and the one that it has
    pub own_accent: Option<String>,
    pub accent: Option<String>,
    /// If its app runs on another computer
    pub remote: Option<Remote>,
    /// Docks don't show it, as it belongs to the desktop.
    pub is_unlisted: bool,
    /// Programs can't press anything in it.
    pub is_for_people: bool,
    /// It is a question of the desktop itself, which stays above the windows of apps.
    pub is_over: bool,
    /// It has tools for another window, such as a palette. That has a small frame, and is in no list or overview.
    pub is_tool: bool,
    /// The app wants someone to look at it, and whether that has happened since
    pub attention: bool,
    pub is_noticed: bool,
    pub parent: Option<String>,
    pub decorations: Decorations,
    /// How high the part with the buttons is, if they are on top of the content.
    pub bar_height: f64,
    /// The kind of toolbar that this is as high as instead
    pub toolbar_kind: Option<usize>,
    /// Where our buttons go in a title bar that the app draws: left, top, width and height
    pub place: Option<[f64; 4]>,
    /// The buttons that there are, if not all
    pub buttons: Option<Vec<String>>,
    pub look: Look,
    pub usage: Use,
    /// What it looks like if we don't draw the frame.
    pub shape: Shape,
    pub resizable: bool,
    /// What is in it is a picture of its size that another program draws.
    pub is_picture: bool,
    /// It should be a sheet, if its parent is there.
    pub wants_sheet: bool,
    /// The app says that its size has nothing to do with the theme.
    pub keeps_size: bool,
    /// It should be as high as what is in it, see `fitted.rs`.
    pub wants_fit: bool,
    /// How high that is, once the compositor has said so
    pub fit: Option<f64>,
    /// Until then, it is new, and nobody sees it.
    pub settles: Option<Instant>,
    /// How high its content is laid out meanwhile: as high as it can get, so nothing needs a scroll bar yet
    pub tall: Option<f64>,
    /// The size that the app wanted, as long as the theme decides what becomes of that
    pub usual: Option<Size>,
    /// What it has become
    pub followed: Option<Size>,
    /// Where its content is as it had to be on the screen after the theme has changed, and where it was
    pub pushed: Option<(Point, Point)>,
    /// What a keyboard has done to it
    pub shrunk: Option<Shrunk>,
    /// All of it is in the area that panels leave, and should stay there.
    pub is_inside: bool,
    /// It is, so the theme decides what that looks like.
    pub is_sheet_of: bool,
    /// It would be a sheet, but the theme has windows or boxes for that.
    pub is_dialog: bool,
    /// What the app says about its frame, which doesn't count for a sheet
    pub own: Decorations,
    /// The app says how small it can be, so it can draw other sizes.
    pub has_least: bool,
    /// What the app is called, for dialogs without a title
    pub app_name: String,
    /// The title bar still changes its color this many times, as someone has pressed what waits for it, and
    /// when it does so next.
    pub flashes: Option<(u8, Instant)>,
    /// Its parent waits for it.
    pub modal: bool,
    /// Its content begins with the title, so a title bar shouldn't have it, too.
    pub has_heading: bool,
    /// What a phone needs to know: whether the text of the status bar should be `light` or `dark` over it, whether it
    /// can be closed now if it comes from below, and whether it stops at half the height first
    pub status_bar: Option<&'static str>,
    /// How the screen of a phone should be while one sees it: `landscape` or `portrait`
    pub orientation: Option<&'static str>,
    pub is_closable: bool,
    pub has_detents: bool,
    /// Where it is on a phone, for as long as it is on one. All else here stays as it was on the desktop then, but for
    /// the size, which is what the app says.
    pub phone: Option<OnPhone>,
    /// Its real window, if there is no desktop
    pub native: Option<Own>,
    /// The size that it had on the desktop, if it was on a phone before the daemon was started again
    pub desk: Option<Size>,
    /// It had all of the phone that it was on last, also the status bar.
    pub fills_phone: bool,
    /// Its content is as large as it can be, such as a map, so Zoom fills the screen.
    pub fills: bool,
    /// How large the content is, as the app says.
    pub size: Size,
    pub min: Size,
    pub max: Size,
    /// Top left corner of the frame.
    pub at: Point,
    /// The one that it was drawn at last. See `drawn_at` in `morph.rs`.
    pub shown_at: Point,
    /// Whether it has been put somewhere.
    pub is_placed: bool,
    /// Where the app wanted it to be.
    asked: Option<Point>,
    /// It has been somewhere before the daemon was started again.
    is_restored: bool,
    /// The height of the title bar that it had then
    old_bar: Option<f64>,
    pub mode: Mode,
    /// What it goes back to from the full screen.
    pub mode_before: Mode,
    /// Where it was, and the size of its content, before it was maximized.
    pub floating: (Point, Size),
    pub minimized: bool,
    pub active: bool,
    pub resizing: bool,
    /// What it is opened from, if the app says that. It goes back there when it is closed.
    pub origin: Option<Origin>,
    /// Which of the things that someone has opened it is for
    pub token: String,
    /// It is drawn where it comes from, until then.
    pub arrival: Option<(Origin, Instant)>,
    /// The edges that are or were dragged. What is opposite of them stays. The app may
    /// only get to draw the last size after that has ended.
    pub dragged: Option<Pull>,
    /// When that has ended.
    pub dropped: Option<Instant>,
    /// The size that its content should have, until the app draws again.
    pub wanted: Option<Size>,
    /// Who used it last.
    pub seat: String,
    pub order: i64,
    /// While it is dragged.
    pub is_grabbed: bool,
    /// The space that it is in, and the desktop that it goes back to from the full screen
    pub space: u64,
    pub home: u64,
    /// Where it goes if its screen is there again
    pub returns: Option<Return>,
    /// Where it is drawn
    pub shift: Shift,
    /// It has been minimized long enough to be hidden, or when that is so. With several screens, also
    /// what is in spaces that one doesn't see.
    pub is_gone: bool,
    pub gone_at: Option<Instant>,
    /// That is why, and not as it is minimized.
    pub has_faded: bool,
    /// When it starts to come from the dock
    pub comes_at: Option<Instant>,
    /// The dock shows it, much smaller, while it is minimized.
    pub in_dock: bool,
    /// Where that is
    pub dock_at: Option<Area>,
    /// It gets larger or smaller.
    pub morph: Option<Morph>,
    /// How it gets where it is until then, if the theme wants something else than usual
    pub pace: Option<(Pace, Instant)>,
    /// It does so while it follows a pointer, which has dragged it out of the place that it filled.
    pub is_torn: bool,
    /// It is a sheet, and its window gets somewhere else bit by bit.
    pub follows: bool,
    /// It is a sheet that is wider than its window, so it has to squeeze to come out of that.
    pub is_wider: bool,
    /// Its frame is on its way to another size.
    pub growth: Option<Growth>,
    /// The size that a sheet should have, as the one that the app has drawn is too large
    pub limit: Option<Size>,
    /// In the full screen, it has a title bar for now, this far from the top. The menu bar is above it, if there is one.
    pub below: Option<f64>,
    /// The space for our buttons if there is no title bar then
    pub room: Room,
    /// Nobody has used the bar at the bottom for a while.
    pub rests: bool,
    /// Something in it was pressed that can be dragged, so it isn't in front yet.
    pub raises_on_click: bool,
    /// It has the keyboard while someone is at the buttons of a window, so it also hears when Alt is released.
    pub hears_release: bool,
    /// All windows are shown, and this one can be chosen.
    pub in_overview: bool,
    /// The menus of its app, if it shows them itself, and which of them is open
    pub titles: Titles,
    /// What a `document-title` in its toolbar says
    pub document: Option<Document>,
    /// Whether the app wants them next to each other, and whether someone has chosen that for it
    pub wants_menu_bar: Option<bool>,
    pub chosen_menu_bar: Option<bool>,
    pub open_title: Option<Which>,
    /// How far to the right its tab was moved, and how wide that is
    pub tab: f64,
    pub tab_width: f64,
}

/// `app:main` → `app_-main`, which no other ID can become.
pub fn id_prefix(id: &str) -> String {
    id.replace('_', "__").replace(':', "_-")
}

impl Window {
    pub fn new(id: &str) -> Self {
        Self {
            prefix: id_prefix(id),
            title: String::new(),
            path: String::new(),
            app: String::new(),
            pid: None,
            icon: None,
            app_icon: None,
            own_accent: None,
            accent: None,
            remote: None,
            is_unlisted: false,
            is_for_people: false,
            is_over: false,
            is_tool: false,
            document: None,
            wants_menu_bar: None,
            chosen_menu_bar: None,
            attention: false,
            is_noticed: false,
            parent: None,
            decorations: Decorations::Bar,
            bar_height: BAR,
            toolbar_kind: None,
            place: None,
            buttons: None,
            look: Look::default(),
            usage: Use::default(),
            shape: Shape::Own,
            resizable: true,
            is_picture: false,
            wants_sheet: false,
            keeps_size: false,
            wants_fit: false,
            fit: None,
            settles: None,
            tall: None,
            usual: None,
            followed: None,
            pushed: None,
            shrunk: None,
            is_inside: false,
            is_sheet_of: false,
            is_dialog: false,
            own: Decorations::Bar,
            has_least: false,
            app_name: String::new(),
            flashes: None,
            modal: false,
            has_heading: false,
            status_bar: None,
            orientation: None,
            is_closable: true,
            has_detents: false,
            phone: None,
            native: None,
            desk: None,
            fills_phone: false,
            fills: false,
            size: Size::default(),
            min: MIN_SIZE,
            max: Size::default(),
            at: Point::default(),
            shown_at: Point::default(),
            is_placed: false,
            asked: None,
            is_restored: false,
            old_bar: None,
            mode: Mode::Floating,
            mode_before: Mode::Floating,
            floating: Default::default(),
            minimized: false,
            active: false,
            resizing: false,
            origin: None,
            token: String::new(),
            arrival: None,
            dragged: None,
            dropped: None,
            wanted: None,
            seat: String::new(),
            order: 0,
            is_grabbed: false,
            space: 1,
            home: 1,
            returns: None,
            shift: Shift::default(),
            is_gone: false,
            gone_at: None,
            has_faded: false,
            comes_at: None,
            in_dock: false,
            dock_at: None,
            morph: None,
            pace: None,
            is_torn: false,
            follows: false,
            is_wider: false,
            growth: None,
            limit: None,
            below: None,
            room: Room::default(),
            rests: false,
            raises_on_click: false,
            hears_release: false,
            in_overview: false,
            titles: Titles::default(),
            open_title: None,
            tab: 0.0,
            tab_width: 0.0,
        }
    }

    pub fn restored(id: &str, saved: &[Prop]) -> Self {
        let mut window = Self::new(id);
        let value = |name| number(saved, name).unwrap_or(0.0);
        window.at = Point {
            x: value("x"),
            y: value("y"),
        };
        let at = Point {
            x: value("floating-x"),
            y: value("floating-y"),
        };
        let size = Size {
            w: value("floating-width"),
            h: value("floating-height"),
        };
        window.floating = (at, size);
        window.mode = Mode::parse(prop(saved, "mode").unwrap_or_default());
        window.mode_before = Mode::parse(prop(saved, "mode-before").unwrap_or_default());
        window.minimized = flag(saved, "minimized");
        window.shown_at = window.at;
        window.is_gone = window.minimized;
        window.home = value("space").max(1.0) as u64;
        window.space = window.home;
        window.returns = prop(saved, "returns").and_then(Return::parse);
        window.order = value("order") as i64;
        window.is_placed = !flag(saved, "unplaced");
        window.is_restored = window.is_placed;
        let usual = number(saved, "usual-width").zip(number(saved, "usual-height"));
        window.usual = usual.map(|(w, h)| Size { w, h });
        window.fit = number(saved, "fit");
        window.is_inside = !flag(saved, "outside");
        window.old_bar = number(saved, "bar").filter(|_| window.is_placed);
        let desk = number(saved, "desk-width").zip(number(saved, "desk-height"));
        window.desk = desk.map(|(w, h)| Size { w, h });
        window
    }

    /// One from before a crash was saved with the title bar of a theme that isn't known yet, or not any
    /// more. Its content stays where it is.
    pub fn use_bar(&mut self) {
        if let Some(old) = self.old_bar.take() {
            self.move_frame(old - self.usual_bar());
        }
    }

    /// The title bar is `by` lower than before.
    pub fn move_frame(&mut self, by: f64) {
        self.floating.0.y += by;
        if self.mode == Mode::Floating && self.is_placed {
            self.at.y += by;
        }
    }

    /// Everything that the app doesn't know.
    pub fn to_save(&self, id: &str) -> Vec<Prop> {
        let mut props = vec![Prop::val("for", id), Prop::val("mode", self.mode.name())];
        if self.mode == Mode::Fullscreen {
            props.push(Prop::val("mode-before", self.mode_before.name()));
        }
        let (at, size) = self.floating;
        for (name, value) in [
            ("x", self.at.x),
            ("y", self.at.y),
            ("floating-x", at.x),
            ("floating-y", at.y),
            ("floating-width", size.w),
            ("floating-height", size.h),
            ("order", self.order as f64),
            ("space", self.home as f64),
            ("bar", self.usual_bar()),
        ] {
            props.push(Prop::val(name, format!("{value}")));
        }
        if let Some(Size { w, h }) = self.usual {
            props.push(Prop::val("usual-width", format!("{w}")));
            props.push(Prop::val("usual-height", format!("{h}")));
        }
        let fit = self.own_height();
        props.extend(fit.map(|h| Prop::val("fit", format!("{h}"))));
        props.extend((!self.is_inside).then(|| Prop::flag("outside")));
        props.extend(self.minimized.then(|| Prop::flag("minimized")));
        let returns = self.returns.as_ref();
        props.extend(returns.map(|r| Prop::val("returns", r.text())));
        props.extend((!self.is_placed).then(|| Prop::flag("unplaced")));
        if let Some(Size { w, h }) = self.phone.as_ref().map(|on| on.desk) {
            props.push(Prop::val("desk-width", format!("{w}")));
            props.push(Prop::val("desk-height", format!("{h}")));
        }
        props
    }

    /// Returns whether the app wants it to be somewhere else.
    pub fn set_props(&mut self, id: &str, props: &[Prop]) -> bool {
        self.title = prop(props, "title").unwrap_or_default().to_owned();
        self.path = prop(props, "path").unwrap_or_default().to_owned();
        self.app = prop(props, "app-id").unwrap_or_default().to_owned();
        self.pid = prop(props, "pid").and_then(|p| p.parse().ok());
        self.icon = prop(props, "icon").map(str::to_owned);
        self.own_accent = prop(props, "accent").map(str::to_owned);
        self.origin = prop(props, "from").map(Origin::parse);
        self.token = prop(props, "token").unwrap_or_default().to_owned();
        // Only alerts can be that, as an app could cover others with it.
        self.is_over = flag(props, "over") && id.starts_with("controls:");
        self.is_for_people = props.iter().any(|p| p.key() == "only-people");
        self.is_unlisted = self.is_tool || self.is_over || flag(props, "unlisted");
        self.wants_menu_bar = match prop(props, "menus") {
            Some("bar") => Some(true),
            Some("button") => Some(false),
            _ => None,
        };
        let attention = flag(props, "attention");
        if attention != self.attention {
            (self.attention, self.is_noticed) = (attention, self.active);
        }
        // The app means one of its own.
        let client = id.split_once(':').map_or("", |(client, _)| client);
        self.parent = prop(props, "parent").map(|p| match p.contains(':') {
            true => p.to_owned(),
            false => format!("{client}:{p}"),
        });
        self.decorations = match prop(props, "decorations") {
            Some("none") => Decorations::None,
            Some("overlay") => Decorations::Overlay,
            _ => Decorations::Bar,
        };
        self.own = self.decorations;
        self.toolbar_kind = prop(props, "bar-height").and_then(Toolbars::kind);
        self.bar_height = number(props, "bar-height")
            .unwrap_or(BAR)
            .clamp(24.0, 200.0);
        self.place = prop(props, "controls").and_then(|place| {
            let numbers: Vec<f64> = place.split(' ').filter_map(|v| v.parse().ok()).collect();
            numbers.try_into().ok()
        });
        let names = prop(props, "buttons").map(|b| b.split(',').map(str::trim));
        self.buttons = names.map(|names| names.map(str::to_owned).collect());
        self.shape = match prop(props, "shape") {
            Some("rect") => Shape::Rect,
            Some("alpha") => Shape::Alpha,
            _ => Shape::Own,
        };
        self.wants_sheet = flag(props, "sheet") && self.parent.is_some();
        self.resizable = !flag(props, "fixed");
        self.is_picture = flag(props, "picture");
        self.keeps_size = flag(props, "keep-size");
        self.wants_fit = flag(props, "fit-height");
        if !self.wants_fit {
            self.fit = None;
        }
        self.modal = flag(props, "modal");
        self.has_heading = flag(props, "heading");
        self.fills = prop(props, "zoom") == Some("fill");
        self.status_bar = match prop(props, "status-bar") {
            Some("light") => Some("light"),
            Some("dark") => Some("dark"),
            _ => None,
        };
        self.orientation = match prop(props, "orientation") {
            Some("landscape") => Some("landscape"),
            Some("portrait") => Some("portrait"),
            _ => None,
        };
        self.is_closable = prop(props, "closable") != Some("false");
        let detents = prop(props, "detents").unwrap_or_default();
        self.has_detents = detents.split_whitespace().any(|d| d == "medium");
        let size = |w, h| Size {
            w: number(props, w).unwrap_or(0.0).max(0.0),
            h: number(props, h).unwrap_or(0.0).max(0.0),
        };
        self.max = size("max-width", "max-height");
        let min = size("min-width", "min-height");
        self.has_least = min.w > 0.0 && min.h > 0.0;
        self.min = Size {
            w: min.w.max(MIN_SIZE.w),
            h: min.h.max(MIN_SIZE.h),
        };

        self.size = size("width", "height");
        if self.wants_fit && self.size.h == 0.0 {
            // It isn't known yet, and what has no height isn't measured.
            self.size.h = self.min.h;
        }
        self.wanted = None;
        if self.dropped.is_some_and(|d| d.elapsed() > LAST_SIZE) {
            // Now it changes for other reasons.
            (self.dragged, self.dropped) = (None, None);
        }
        // It grows to where it is dragged.
        if let Some(pull) = &mut self.dragged {
            let by = pull.moves(self.size);
            (self.at.x, self.at.y) = (self.at.x + by.x, self.at.y + by.y);
        }
        let asked = number(props, "x").zip(number(props, "y"));
        let asked = asked.map(|(x, y)| Point { x, y });
        self.is_restored &= asked.is_some();
        let is_moved = asked != self.asked;
        if is_moved {
            self.asked = asked;
            let was_there = std::mem::take(&mut self.is_restored);
            if let Some(at) = asked.filter(|_| !was_there)
                && self.mode == Mode::Floating
            {
                self.at = Point {
                    x: at.x,
                    y: at.y - self.bar(),
                };
                self.is_placed = true;
            }
        }
        is_moved
    }

    /// The app has no say in where it is.
    pub fn is_placed_by_us(&self) -> bool {
        self.asked.is_none() || self.is_dialog
    }

    /// What docks and so on know about it.
    pub fn info(&self, id: &str) -> Vec<Prop> {
        let texts = [
            ("window", id),
            ("title", &self.title),
            ("app-id", &self.app),
            ("parent", self.parent.as_deref().unwrap_or_default()),
            ("mode", self.shown_mode()),
            ("status-bar", self.status_bar.unwrap_or_default()),
        ];
        let texts = texts.into_iter().filter(|(_, text)| !text.is_empty());
        let mut props: Vec<Prop> = texts.map(|(k, v)| Prop::val(k, v.to_owned())).collect();
        props.extend(self.pid.map(|p| Prop::val("pid", p.to_string())));
        props.extend(self.is_unlisted.then(|| Prop::flag("unlisted")));
        props.extend(self.is_for_people.then(|| Prop::flag("only-people")));
        props.extend(self.is_over.then(|| Prop::flag("over")));
        props.extend(self.icon.iter().map(|i| Prop::val("icon", i.clone())));
        props.extend(self.accent_prop());
        props.push(Prop::val("order", self.order.to_string()));
        props.push(Prop::val("space", self.space.to_string()));
        props.push(Prop::val("view", format!("{}-root", self.prefix)));
        let flags = [
            ("menu-bar", self.shows_menus()),
            ("active", self.active),
            // None is on a phone.
            ("minimized", self.minimized && self.phone.is_none()),
            ("attention", self.attention && !self.is_noticed),
        ];
        props.extend(flags.iter().filter(|f| f.1).map(|f| Prop::flag(f.0)));
        props
    }

    /// It fills the whole screen of a desktop now.
    pub fn is_full_on_desk(&self) -> bool {
        self.mode == Mode::Fullscreen && self.phone.is_none()
    }

    /// The mode as others hear it
    fn shown_mode(&self) -> &'static str {
        self.phone
            .as_ref()
            .map_or(self.mode.name(), OnPhone::mode_name)
    }

    /// The app draws the frame itself.
    pub fn is_undecorated(&self) -> bool {
        self.decorations == Decorations::None
    }

    pub fn is_sheet(&self) -> bool {
        self.decorations == Decorations::Sheet
    }

    pub fn is_box(&self) -> bool {
        self.decorations == Decorations::Box
    }

    /// It is a dialog that belongs to its parent, whatever it looks like. There is a view around its frame then,
    /// so that it can become a sheet, and its content is in one, too.
    pub fn is_wrapped(&self) -> bool {
        self.is_sheet() || self.is_dialog
    }

    /// People can drag its edges. What apps make as a sheet can only do that if they say how small it can be.
    pub fn can_resize(&self) -> bool {
        let is_free = !self.is_dialog || (self.has_least && !self.is_box());
        self.resizable && !self.is_sheet() && is_free && !self.fits()
    }

    /// The look of all windows, as it is for this one
    pub fn own_look(&self, look: Look) -> Look {
        match self.is_tool {
            true => look.small(),
            false => look,
        }
    }

    /// Make it what the theme wants dialogs to be, if it is one that apps mean as a sheet.
    pub fn use_sheet_look(&mut self) {
        (self.decorations, self.is_dialog) = match (self.is_sheet_of, self.look.sheets, self.own) {
            (false, ..) => (self.own, false),
            (_, Sheets::Sheet, _) => (Decorations::Sheet, false),
            // One that isn't modal can be moved, as people also need what is behind it.
            (_, Sheets::Box, _) if self.modal => (Decorations::Box, true),
            // Its own title bar looks like those of other windows of that kind.
            (_, _, Decorations::None) => (Decorations::None, true),
            _ => (Decorations::Bar, true),
        };
        if self.is_sheet_of {
            self.mode = Mode::Floating;
        }
        if self.is_dialog {
            // They open at once.
            self.origin = None;
        }
    }

    /// What its title bar says
    pub fn shown_title(&self) -> &str {
        let is_said = self.has_heading && (self.is_over || !self.app_name.is_empty());
        let is_without = self.title.is_empty() || is_said;
        match (self.is_dialog || self.has_heading) && is_without {
            true => &self.app_name,
            false => &self.title,
        }
    }

    /// What stands next to the title: the file that the window is about, or its toolbar, if that says more
    pub fn shown_path(&self) -> &str {
        match &self.document {
            Some(document) if self.path.is_empty() => &document.path,
            _ => &self.path,
        }
    }

    /// What the title bar says. The title in the toolbar has a note, such as that something isn't saved.
    pub fn bar_title(&self) -> String {
        match &self.document {
            Some(Document { title, note, .. }) if !note.is_empty() => format!("{title}  —  {note}"),
            Some(document) if !document.title.is_empty() => document.title.clone(),
            _ => self.shown_title().to_owned(),
        }
    }

    /// Its title bar is that of the active window, unless it flashes.
    pub fn looks_active(&self) -> bool {
        self.active && self.flashes.is_none_or(|(times, _)| times % 2 == 1)
    }

    /// Where a sheet of this size goes that belongs to this window
    pub fn place_for_sheet(&self, size: Size, free: Area) -> Point {
        let bar = match (self.decorations, self.place) {
            (Decorations::Overlay, _) => self.pushed() + self.bar() + self.bar_height(),
            // The buttons are in the middle of it.
            (Decorations::None, Some([_, top, _, height])) => 2.0 * top + height,
            (Decorations::None, _) if self.mode != Mode::Fullscreen => OWN_BAR,
            _ => self.bar(),
        };
        let at = self.drawn_at();
        let x = at.x + (self.size.w - size.w) / 2.0;
        let end = free.at.x + (free.size.w - size.w).max(0.0);
        Point {
            x: x.min(end).max(free.at.x).round(),
            y: (at.y + bar).round(),
        }
    }

    /// How high the part with the buttons is, if they are on top of the content
    pub fn bar_height(&self) -> f64 {
        let kind = self.toolbar_kind;
        kind.map_or(self.bar_height, |kind| self.look.toolbars.height(kind))
    }

    /// The height of the title bar, if there is one.
    pub fn bar(&self) -> f64 {
        match self.mode {
            Mode::Fullscreen => 0.0,
            _ => self.usual_bar(),
        }
    }

    /// The one that it has outside of the full screen, together with the menus below it
    pub fn usual_bar(&self) -> f64 {
        self.usual_title_bar()
            + if self.has_menus_row() {
                self.look.menus_height()
            } else {
                0.0
            }
    }

    fn usual_title_bar(&self) -> f64 {
        match self.decorations {
            // That of the platform is outside of what it is for us.
            _ if self.native.is_some() => 0.0,
            Decorations::Bar => self.look.bar(),
            // Menus are below one.
            Decorations::Overlay if self.look.has_titlebars || self.has_menus_row() => {
                self.look.bar()
            }
            _ => 0.0,
        }
    }

    /// The height of the title bar without the menus
    pub fn title_bar(&self) -> f64 {
        match self.mode {
            Mode::Fullscreen => 0.0,
            _ => self.usual_title_bar(),
        }
    }

    /// The top left corner of the content.
    pub fn content(&self) -> Point {
        Point {
            x: self.at.x,
            y: self.at.y + self.bar(),
        }
    }

    pub fn clamp(&self, size: Size) -> Size {
        let limit = |v: f64, min: f64, max: f64| {
            let v = if max > 0.0 { v.min(max) } else { v };
            v.max(min).round()
        };
        Size {
            w: limit(size.w, self.min.w, self.max.w),
            h: limit(size.h, self.min.h, self.max.h),
        }
    }

    /// The same, but in the proportions of `size`: that, `scale` times as large
    pub fn clamp_scaled(&self, size: Size, scale: f64) -> Size {
        let Size { w, h } = size;
        let most = |max: f64, size: f64| match max > 0.0 {
            true => max / size.max(1.0),
            false => f64::INFINITY,
        };
        let largest = most(self.max.w, w).min(most(self.max.h, h));
        let smallest = (self.min.w / w.max(1.0)).max(self.min.h / h.max(1.0));
        let scale = scale.min(largest).max(smallest);
        self.clamp(Size {
            w: w * scale,
            h: h * scale,
        })
    }

    /// Put it where at least a part of the bar can be reached.
    pub fn keep_reachable(&mut self, free: Area) {
        let Size { w, h } = free.size;
        let end = Point {
            x: free.at.x + (w - REACHABLE).max(0.0),
            y: free.at.y + (h - BAR).max(0.0),
        };
        let start = free.at.x + (REACHABLE - self.size.w).min(0.0);
        self.at.x = self.at.x.min(end.x).max(start);
        self.at.y = self.at.y.min(end.y).max(free.at.y);
    }

    /// An app may not be able to get as small as the part of the screen that it should fill. Then it
    /// covers more of the others, rather than being outside of the screen.
    pub fn keep_in_tile(&mut self, whole: Area, free: Area) {
        let Mode::Tile(_) = self.mode else {
            return;
        };
        let Some(area) = self.mode.area(whole, free) else {
            return;
        };
        let fit = |at: f64, size: f64, start: f64, all: f64| at.min(start + all - size).max(start);
        self.at = Point {
            x: fit(area.at.x, self.size.w, free.at.x, free.size.w),
            y: fit(area.at.y, self.size.h + self.bar(), free.at.y, free.size.h),
        };
    }

    /// Put it where its mode wants it to be. Returns how large its content should be, or
    /// `None` if that is up to the app.
    pub fn arrange(&mut self, whole: Area, free: Area) -> Option<Size> {
        self.dragged = None;
        let Some(Area { at, size }) = self.mode.area(whole, free) else {
            self.at = self.floating.0;
            let size = self.floating.1;
            return (size.w > 0.0).then_some(size);
        };
        self.at = at;
        Some(Size {
            w: size.w,
            h: size.h - self.bar(),
        })
    }

    /// What is minimized may be shown in the dock, so it is in front of that.
    fn drawn_order(&self) -> i64 {
        match self.in_dock {
            // They don't cover each other there, except for dialogs, which stay in front.
            true => IN_DOCK + self.order.rem_euclid(1000),
            false => self.order,
        }
    }

    /// Events are only asked for while they matter, as there are many of them.
    pub fn events(&self) -> String {
        let release = if self.hears_release {
            ", keyup capture"
        } else {
            ""
        };
        let events = match self.is_grabbed || self.in_overview {
            _ if self.in_overview => {
                "pointerdown capture, keydown capture, pointermove capture, pointerup capture, pointerenter, lostpointercapture"
            }
            true => {
                "pointerdown capture, keydown capture, pointermove, pointerup, pointerleave, lostpointercapture"
            }
            false if self.raises_on_click => "pointerdown capture, keydown capture, click capture",
            // The menu bar stays while the pointer is at the toolbar, whatever the app has there.
            false if self.is_pushed() => {
                "pointerdown capture, keydown capture, pointermove capture, pointerleave"
            }
            false => "pointerdown capture, keydown capture",
        };
        format!("{events}{release}")
    }

    /// Only what is in the window in front reflects its surroundings. That takes pictures of
    /// them, and shows where one is.
    pub fn matte(&self) -> Prop {
        Prop::val("matte", if self.active { "false" } else { "true" })
    }

    fn frame_class(&self) -> String {
        let shown = if self.is_gone { "hidden" } else { "" };
        let look = match (self.decorations, self.active) {
            (Decorations::None, _) => "",
            (Decorations::Sheet, _) => "skin-sheet",
            // One sees what is behind it next to the tab, and can use that.
            _ if self.has_tab() => "pointer-events-none",
            (_, active) => window_skin(active),
        };
        // The end of the content is outside of the screen while it is further down.
        let cut = if self.has_room() {
            " overflow-clip"
        } else {
            ""
        };
        // It comes out as soon as it is known how high it is.
        let waits = match self.is_sheet() && self.settles.is_some() {
            true => " emerge-0",
            false => "",
        };
        format!("absolute {shown} {} {look}{cut}{waits}", self.rounded())
    }

    /// It has a frame around it, instead of a shadow and lines.
    pub fn has_frame(&self) -> bool {
        self.look.has_frame() && !self.is_undecorated()
    }

    /// Those with beads are only round at the top, as if they were standing.
    fn has_square_foot(&self) -> bool {
        self.look.signs == crate::signs::Signs::Beads
            && !self.is_undecorated()
            && !self.shift.is_lifted
    }

    fn rounded(&self) -> &'static str {
        match self.radius() > 0.0 || self.shift.is_lifted {
            _ if self.has_frame() => "",
            true if self.has_square_foot() && self.is_sheet() => "",
            true if self.is_sheet() => "rounded-b-window",
            true if self.has_square_foot() => "rounded-t-window",
            true => "rounded-window",
            false => "",
        }
    }

    /// The shadow and the line around it. Those of a rectangle cost next to nothing. For any
    /// other shape, the window has to be drawn into a texture first.
    fn edges(&self) -> [Prop; 3] {
        let is_bead = self.look.signs == crate::signs::Signs::Beads;
        // The shadow is enough around these.
        let outer = if is_bead || self.is_box() {
            SOFT
        } else {
            OUTER
        };
        let shadow = match self.active {
            // It isn't far above its window.
            true if self.is_sheet() && is_bead => "0 5px 14px rgba(0,0,0,0.65)",
            true if self.is_sheet() || self.is_box() => "0 6px 18px rgba(0,0,0,0.35)",
            false if self.is_sheet() || self.is_box() => "0 4px 12px rgba(0,0,0,0.25)",
            // Close and dark, as if they were thick
            true if is_bead => "0 8px 17px rgba(0,0,0,0.7), 0 5px 12px rgba(0,0,0,0.4)",
            false if is_bead => "0 4px 11px rgba(0,0,0,0.45), 0 2px 6px rgba(0,0,0,0.2)",
            true => "0 22px 70px rgba(0,0,0,0.8)",
            false => "0 10px 30px rgba(0,0,0,0.58)",
        };
        let shape = match self.mode {
            _ if self.has_frame() => Shape::Own,
            Mode::Floating if self.is_undecorated() => self.shape,
            Mode::Floating => Shape::Rect,
            // One sees what is behind it.
            _ if self.shift.is_lifted => Shape::Rect,
            _ => Shape::Own,
        };
        let (rect, alpha, outline) = match shape {
            Shape::Rect => (shadow, "none", outer.to_owned()),
            Shape::Alpha => ("none", shadow, format!("{outer}, {INNER}")),
            Shape::Own => ("none", "none", "none".to_owned()),
        };
        [
            Prop::val("box-shadow", rect),
            Prop::val("drop-shadow", alpha),
            Prop::val("outline", outline),
        ]
    }

    /// The inner line of a rectangle, which is on top of what is in the window.
    pub fn line_props(&self) -> [Prop; 3] {
        let is_shown =
            self.mode == Mode::Floating && (!self.is_undecorated() || self.shape == Shape::Rect);
        if self.has_frame() {
            // One that fills the screen or a part of it has nothing around it, but there can be something behind
            // its title bar, as in a frame of glass.
            if !is_shown && self.mode != Mode::Fullscreen && !self.has_tab() {
                let class = "absolute left-0 top-0 w-full h-full pointer-events-none skin-window-frame \
                             skin-window-frame-active skin-window-frame-filled border-0";
                return [
                    Prop::val("class", class),
                    Prop::val("outline", "none"),
                    Prop::val("order", "-1"),
                ];
            }
            let look = match (is_shown, self.active) {
                (false, _) => "hidden",
                _ if self.is_box() => {
                    "skin-window-frame skin-window-frame-active skin-window-frame-box"
                }
                (_, true) => "skin-window-frame skin-window-frame-active",
                (_, false) => "skin-window-frame",
            };
            // It is around the window, and takes nothing from it. A tab stands on it.
            let (width, top) = match self.look.frame() {
                _ if self.is_box() => (self.look.frame_box(), self.look.frame_box()),
                frame => frame,
            };
            let above = if self.has_tab() {
                self.title_bar() - top
            } else {
                -top
            };
            let bottom = if self.is_box() {
                width
            } else {
                self.look.frame_bottom()
            };
            let foot = match bottom == width {
                true => String::new(),
                false => format!(" border-b-[{bottom}px]"),
            };
            let class = format!(
                "absolute left-[-{width}px] top-[{above}px] right-[-{width}px] bottom-[-{bottom}px] \
                 pointer-events-none {look} border-[{width}px] border-t-[{top}px]{foot}"
            );
            // Buttons can reach into it from the title bar.
            return [
                Prop::val("class", class),
                Prop::val("outline", "none"),
                Prop::val("order", "-1"),
            ];
        }
        let class = format!(
            "absolute left-0 top-0 w-full h-full pointer-events-none {}",
            self.rounded()
        );
        let outline = if is_shown { INNER } else { "none" };
        [
            Prop::val("class", class),
            Prop::val("outline", outline),
            Prop::val("order", "0"),
        ]
    }

    /// The line around the content, which some themes have in the frame and at the end of the title bar
    pub fn inner_props(&self) -> [Prop; 2] {
        let bar = self.bar();
        let is_shown = self.has_frame() && bar > 0.0 && self.mode == Mode::Floating;
        let class = match is_shown {
            true => {
                "absolute left-[-2px] right-[-2px] bottom-[-2px] pointer-events-none \
                 skin-window-content-line"
            }
            false => "hidden",
        };
        [Prop::val("class", class), length("top", bar - 2.0)]
    }

    /// The lines on top of all that is in the window
    fn write_lines<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        let part = |name: &str| format!("{}-{name}", self.prefix);
        self.write_back(em)?;
        em.patch("view", &part("line"), &self.line_props())?;
        em.patch("view", &part("inner"), &self.inner_props())?;
        for (name, class) in self.marks() {
            em.patch("view", &part(name), &[class])?;
        }
        self.draw_labels(em)
    }

    /// Whether the theme writes what there is to say about a window below it, in the frame
    pub fn has_labels(&self) -> bool {
        self.look.has_labels && self.has_frame() && !self.is_sheet() && !self.is_box()
    }

    /// The app, whether the window is the active one, and its size. They are only there to be seen: others get to know that from
    /// the window itself.
    fn draw_labels<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        if !self.has_labels() {
            return Ok(());
        }
        let part = |name: &str| format!("{}-{name}", self.prefix);
        let high = self.look.frame_bottom();
        let is_shown = self.mode == Mode::Floating && high >= LEAST_FOR_LABELS;
        let class = match is_shown {
            true => format!(
                "absolute dir-auto left-1 right-1 bottom-[-{high}px] h-[{high}px] flex-row items-center \
                 justify-between gap-3 overflow-hidden pointer-events-none"
            ),
            false => "hidden".to_owned(),
        };
        let props = [
            Prop::val("class", class),
            Prop::val("aria-hidden", "true"),
            Prop::val("order", "-1"),
        ];
        let state = match self.active {
            true => tr!("Active"),
            false => tr!("Inactive"),
        };
        let size = format!("{} × {}", self.size.w.round(), self.size.h.round());
        let look = match self.active {
            true => "skin-window-label skin-window-label-active",
            false => "skin-window-label",
        };
        let second = second::of(Kind::Title, "xs", &state);
        let second = second.map_or("", |s| s.text).to_owned();
        let texts = [
            ("labelapp", self.app.clone()),
            (
                "labelstate",
                format!("{state} {second}").trim_end().to_owned(),
            ),
            ("labelsize", size),
        ];
        em.upsert_with("view", &part("labels"), &props, |em| {
            texts.into_iter().try_for_each(|(name, content)| {
                let class = match content.is_empty() {
                    true => "hidden".to_owned(),
                    false => format!("text-xs whitespace-nowrap {look}"),
                };
                let props = [Prop::val("content", content), Prop::val("class", class)];
                em.upsert("text", &part(name), &props)
            })
        })
    }

    /// What some themes have at the corners of the frame. They show where it can be resized to both sides, and are only
    /// there to be seen.
    pub fn marks(&self) -> Vec<(&'static str, Prop)> {
        let corners = self.look.corners;
        if corners == Corners::Plain || !self.has_frame() || self.is_sheet() {
            return Vec::new();
        }
        let is_shown = self.mode == Mode::Floating && self.can_resize() && self.bar() > 0.0;
        let (wide, high) = self.look.frame();
        let low = self.look.frame_bottom();
        // Notches go on where the buttons at the sides end, and the title bar.
        let (button, _) = self.look.button();
        let (across, below) = (button - 1.0, self.title_bar() - 1.0);
        let marks = MARKS.into_iter().map(|(name, x, y, is_level)| {
            // Their first pixel is on the line next to a button.
            let across = if x == "left" { across } else { across - 1.0 };
            let (thick, away) = match y {
                "top" => (high, below),
                _ => (low, button - 2.0),
            };
            let (size, along) = match (corners, is_level) {
                // Lines through the part of the frame above, below or beside the window
                (Corners::Notches, true) => (
                    format!("w-[{wide}px] h-[2px]"),
                    format!("{x}-[-{wide}px] {y}-[{away}px]"),
                ),
                (Corners::Notches, false) => (
                    format!("w-[2px] h-[{thick}px]"),
                    format!("{x}-[{across}px] {y}-[-{thick}px]"),
                ),
                (_, true) => (
                    format!("w-[{ARM}px] h-[{thick}px]"),
                    format!("{x}-[-{wide}px] {y}-[-{thick}px]"),
                ),
                (_, false) => (
                    format!("w-[{wide}px] h-[{ARM}px]"),
                    format!("{x}-[-{wide}px] {y}-[-{thick}px]"),
                ),
            };
            // Notches are across a part of it that is at least wide enough for its own lines.
            let part = if is_level { wide } else { thick };
            let is_shown = is_shown && (corners != Corners::Notches || part >= 3.0);
            let look = match is_level {
                true => "skin-window-frame-mark skin-window-frame-mark-level",
                false => "skin-window-frame-mark",
            };
            let class = match is_shown {
                true => format!("absolute {along} {size} pointer-events-none {look}"),
                false => "hidden".to_owned(),
            };
            (name, Prop::val("class", class))
        });
        marks.collect()
    }

    /// Radius of the corners at the bottom, which the app has to round itself.
    pub fn radius(&self) -> f64 {
        match (self.is_undecorated(), self.mode) {
            _ if self.look.has_frame() || self.native.is_some() => 0.0,
            (false, Mode::Floating) => 12.0,
            _ => 0.0,
        }
    }

    /// The part of the screen that a sheet can be seen in
    fn clip_props(&self) -> Vec<Prop> {
        if self.is_dialog {
            // It is only there for the order, as the frame has a place of its own.
            let class = "absolute left-0 top-0 w-full h-full pointer-events-none";
            return vec![
                Prop::val("class", class),
                Prop::val("order", self.drawn_order().to_string()),
            ];
        }
        let shown = if self.is_gone { "hidden" } else { "" };
        // What is in it stays in the middle while it gets wider.
        let class =
            format!("absolute flex-col items-center overflow-clip pointer-events-none {shown}");
        let (size, room) = (self.drawn(), self.room());
        let mut props = vec![
            Prop::val("class", class),
            Prop::val("order", self.drawn_order().to_string()),
            length("left", self.at.x + (size.w - room.w) / 2.0 - SHEET_SIDE),
            length("top", self.at.y),
            length("width", room.w + 2.0 * SHEET_SIDE),
            length("height", room.h + SHEET_BELOW),
        ];
        // It gets smaller around its middle, which isn't that of the sheet.
        let mut shift = self.shift;
        let below = room.h + SHEET_BELOW - size.h;
        shift.y -= (1.0 - shift.scale * shift.stretch.1) * below / 2.0;
        props.extend(
            shift
                .props()
                .into_iter()
                .filter(|p| p.key() != "transition"),
        );
        let moves = self.gliding(&shift.transition(), &["left", "top"]);
        props.push(Prop::val("transition", moves));
        props
    }

    /// How large the frame of a sheet is, and how it gets there
    fn sheet_props(&self) -> [Prop; 4] {
        let size = self.drawn();
        let moves = self.growing("emerge 350ms ease-in-out", &["width", "height"]);
        [
            length("width", size.w),
            length("height", size.h),
            Prop::val("transition", moves),
            Prop::val("emerge-flat", if self.is_wider { "false" } else { "true" }),
        ]
    }

    /// What a sheet comes out of is above it, and casts a shadow.
    fn shade_props(&self) -> [Prop; 3] {
        let moves = self.growing("opacity 350ms ease-in-out", &["width"]);
        // While it waits, nothing of it is out yet.
        let shadow = match self.has_frame() || self.settles.is_some() {
            true => "none",
            false => "0 1px 5px rgba(0,0,0,0.35)",
        };
        [
            length("width", self.drawn().w),
            Prop::val("transition", moves),
            Prop::val("box-shadow", shadow),
        ]
    }

    fn shade(&self) -> Vec<Prop> {
        if self.is_dialog {
            return vec![Prop::val("class", "hidden")];
        }
        let mut shade = vec![
            Prop::val("class", "absolute pointer-events-none"),
            length("top", -4.0),
            length("height", 4.0),
            Prop::val("enter", "opacity-0"),
            Prop::val("exit", "opacity-0"),
        ];
        shade.extend(self.shade_props());
        shade
    }

    /// Where the frame of a window is drawn that isn't a sheet
    /// Nothing in the window that waits for a modal dialog gets the focus.
    pub fn waits(&self) -> Option<Prop> {
        let parent = self.parent.as_ref().filter(|_| self.modal)?;
        let root = format!("{}-root", id_prefix(parent));
        Some(Prop::val("focus-instead", root))
    }

    fn moves(&self) -> Vec<Prop> {
        let mut props = self.shift.props().to_vec();
        props.retain(|p| p.key() != "transition");
        let places = ["width", "height", "left", "top"];
        let moves = self.growing(&self.shift.transition(), &places);
        let moves = self.gliding(&moves, &places);
        props.push(Prop::val("transition", moves));
        props
    }

    /// Whether the content is in a view as large as the frame, which can cut it off while that gets
    /// another size.
    pub fn has_mask(&self) -> bool {
        self.is_wrapped() || (!self.resizable && !self.is_undecorated())
    }

    fn mask_props(&self) -> [Prop; 3] {
        let corners = match self.bar() > 0.0 && self.mode == Mode::Floating {
            _ if self.has_frame() || self.has_square_foot() => "",
            true => "rounded-b-window",
            false => self.rounded(),
        };
        // Where a smaller content ends already, one would see through the window.
        let is_cut = self.is_cut() || self.glides();
        let cut = match is_cut {
            // It is larger than the screen, and the app can't make it smaller.
            true if self.is_box() => "overflow-y-scroll skin-window-content",
            true => "overflow-clip skin-window-content",
            false => "",
        };
        let class = format!(
            "absolute left-0 right-0 bottom-0 flex-col {corners} {cut}{}",
            self.above_tab()
        );
        [
            Prop::val("class", class),
            length("top", self.bar()),
            Prop::val("clip-corners", if is_cut { "true" } else { "false" }),
        ]
    }

    fn write_mask<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        if !self.has_mask() {
            return Ok(());
        }
        // The content stays below the title bar until both are drawn again.
        let [class, _, cut] = self.mask_props();
        em.patch("view", &format!("{}-mask", self.prefix), &[class, cut])?;
        if !self.fits() {
            return Ok(());
        }
        // We have chosen the height, and not the app, so nothing else draws it.
        let height = self.content_height();
        let size = [length("width", self.size.w), length("height", height)];
        em.patch("view", &format!("{}-content", self.prefix), &size)
    }

    /// Where it goes when it is closed: what it was opened from, or just a bit further away
    pub fn exit(&self) -> Option<Prop> {
        if self.is_wrapped() {
            return None;
        }
        let origin = match self.look.opening {
            Opening::None => self.origin,
            opening if opening.is_still() => None,
            Opening::Glass => Some(Origin::Usual(Opening::Glass)),
            opening => self.origin.or(Some(Origin::Usual(opening))),
        };
        Some(origin?.exit(self.frame()))
    }

    pub fn write_position<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        if self.phone.is_some() {
            return self.write_on_phone(em);
        }
        if self.native.is_some() {
            return self.write_native(em);
        }
        let root = format!("{}-root", self.prefix);
        if self.is_sheet() {
            let props = [
                Prop::val("class", self.frame_class()),
                Prop::val("events", self.events()),
                self.matte(),
            ];
            em.patch("view", &format!("{}-wrap", self.prefix), &self.clip_props())?;
            em.patch("view", &root, &props)?;
            em.patch("view", &root, &self.sheet_props())?;
            em.patch("view", &root, &self.edges())?;
            let shade = format!("{}-shade", self.prefix);
            em.patch("view", &shade, &self.shade_props())?;
            self.write_mask(em)?;
            return self.write_lines(em);
        }
        if self.is_dialog {
            em.patch("view", &format!("{}-wrap", self.prefix), &self.clip_props())?;
        }
        let class = self.frame_class();
        let at = self.drawn_at();
        let (x, y) = (format!("{}", at.x), format!("{}", at.y));
        let (order, events) = (self.drawn_order().to_string(), self.events());
        byo_write!(em,
            @view {root.as_str()} class={class} left={x} top={y} order={order} events={events}
        )?;
        em.patch("view", &root, &[self.matte()])?;
        em.patch("view", &root, &self.moves())?;
        if self.is_box() || self.fits() {
            let size = self.drawn();
            let height = size.h + self.bar();
            em.patch(
                "view",
                &root,
                &[length("width", size.w), length("height", height)],
            )?;
        }
        if let Some(exit) = self.exit() {
            em.patch("view", &root, &[exit])?;
        } else if !self.is_wrapped() {
            em.patch("view", &root, &[Prop::remove("exit")])?;
        }
        self.write_mask(em)?;
        em.patch("view", &root, &self.edges())?;
        self.write_lines(em)?;
        if self.bar() > 0.0 {
            self.draw_bar(em)?;
        }
        em.patch(
            "view",
            &format!("{}-content", self.prefix),
            &self.content_props(),
        )?;
        self.draw_controls(em)
    }

    /// What the content has to know if something is on top of it. What it doesn't do with clicks
    /// next to our buttons moves the window.
    fn content_props(&self) -> Vec<Prop> {
        let place = match self.decorations {
            // A sheet gets wider on both sides.
            Decorations::Sheet => "self-center",
            // What is in it scrolls if it doesn't fit.
            Decorations::Box => "shrink-0",
            _ if self.has_mask() => "left-0",
            // It is laid out again whenever the frame has another size, see `morph.rs`.
            _ => "left-0 right-0 bottom-0",
        };
        // Below a title bar, it isn't round at the top. What is in it asks the closest view that is round.
        let has_bar = self.decorations == Decorations::Overlay && self.bar() > 0.0;
        let corners = match has_bar && !self.has_mask() {
            true if !self.rounded().is_empty() && !self.has_square_foot() => "rounded-b-window",
            _ => "",
        };
        let position = if self.is_box() {
            "relative"
        } else {
            "absolute"
        };
        let class = format!("{position} {place} @window {corners}");
        let (above, down) = (self.above_tab(), self.push_class());
        let class = format!("{}{above}{down}", class.trim_end());
        let mut props = vec![Prop::val("class", class)];
        if self.decorations != Decorations::Overlay {
            props.extend(self.fits().then(|| Prop::val("events", "fit")));
            return props;
        }
        let events = match self.fits() {
            true => "pointerdown,click,dblclick,fit",
            false => "pointerdown,click,dblclick",
        };
        props.push(Prop::val("events", events));
        props.extend(self.covered().props());
        props
    }

    pub fn expand<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        match self.phone.is_some() {
            true => self.draw_on_phone(em, true),
            false => self.draw(em, true),
        }
    }

    /// Draw all of it again, around content that stays.
    pub fn draw_again<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        match self.phone.is_some() {
            true => self.draw_on_phone(em, false),
            false => self.draw(em, false),
        }
    }

    /// The frame with its content. `is_answer` says that this answers `?expand`, so what the app has in the window
    /// needs a place.
    fn draw<W: Write>(&self, em: &mut Emitter<W>, is_answer: bool) -> io::Result<()> {
        if let Some(own) = &self.native {
            return self.draw_native(em, own, is_answer);
        }
        if !self.is_wrapped() {
            return self.expand_frame(em, is_answer);
        }
        let clip = format!("{}-wrap", self.prefix);
        let mut around = self.clip_props().to_vec();
        around.extend(self.device());
        em.upsert_with("view", &clip, &around, |em| {
            self.expand_frame(em, is_answer)?;
            em.upsert("view", &format!("{}-shade", self.prefix), &self.shade())
        })
    }

    /// Draw a dialog as something else, a sheet or not, around content that stays.
    pub fn wrap_again<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        let part = |name: &str| format!("{}-{name}", self.prefix);
        let mut around = self.clip_props().to_vec();
        around.extend(self.device());
        em.upsert("view", &part("wrap"), &around)?;
        em.upsert("view", &part("root"), &self.root_props())?;
        em.upsert("view", &part("shade"), &self.shade())?;
        em.patch("view", &part("mask"), &self.mask_props())?;
        em.patch("view", &part("content"), &self.content_props())
    }

    /// The parts of the frame that there can be on a desktop only. Those that there aren't don't matter.
    pub fn desk_parts(&self) -> Vec<&'static str> {
        let mut parts = self.built();
        parts.extend(["line", "inner", "shade", "swipe", "lost", "badge"]);
        parts.extend(GRIPS.map(|(name, _)| name));
        parts
    }

    /// What says that it is on a desktop, if the main screen isn't one
    fn device(&self) -> Option<Prop> {
        self.look
            .says_device
            .then(|| Prop::val("device", "desktop"))
    }

    /// What gives everything in it the accent color of its app
    pub fn accent_prop(&self) -> Option<Prop> {
        let accent = self.accent.as_ref()?;
        Some(Prop::val("accent", accent.clone()))
    }

    fn root_props(&self) -> Vec<Prop> {
        let (bar, at, size) = (self.bar(), self.drawn_at(), self.drawn());
        let mut root = vec![
            Prop::val("class", self.frame_class()),
            Prop::val("order", self.drawn_order().to_string()),
            Prop::val("events", self.events()),
            length("left", at.x),
            length("top", at.y),
            length("width", size.w),
            length("height", size.h + bar),
        ];
        if self.is_sheet() {
            root.retain(|p| !matches!(p.key(), "left" | "top" | "width" | "height" | "order"));
            root.extend(self.sheet_props());
            root.extend([
                length("top", 0.0),
                Prop::val("pointer-events", "auto"),
                Prop::val("enter", "emerge-0"),
                Prop::val("exit", "emerge-0"),
            ]);
        } else {
            root.extend(self.moves());
            root.extend(self.exit());
        }
        if self.is_dialog {
            root.push(Prop::val("pointer-events", "auto"));
        }
        root.extend(self.waits());
        // What is around a dialog says it for that.
        root.extend(self.device().filter(|_| !self.is_wrapped()));
        root.extend(self.accent_prop());
        root.extend(self.edges());
        root.push(self.matte());
        root
    }

    fn expand_frame<W: Write>(&self, em: &mut Emitter<W>, is_answer: bool) -> io::Result<()> {
        let part = |name: &str| format!("{}-{name}", self.prefix);
        let (bar, root) = (self.bar(), self.root_props());
        let mut content = match self.has_mask() {
            true => vec![
                length("top", 0.0),
                length("width", self.size.w),
                length("height", self.content_height()),
            ],
            false => vec![length("top", bar)],
        };
        content.extend(self.content_props());
        em.upsert_with("view", &part("root"), &root, |em| {
            self.draw_back(em)?;
            if bar > 0.0 {
                self.expand_bar(em)?;
            }
            self.draw_menus_row(em)?;
            let draw_content = |em: &mut Emitter<W>| self.put_content(em, &content, is_answer);
            match self.has_mask() {
                true => em.upsert_with("view", &part("mask"), &self.mask_props(), draw_content)?,
                false => draw_content(em)?,
            }
            self.expand_line(em)?;
            em.upsert("view", &part("inner"), &self.inner_props())?;
            self.draw_marks(em)?;
            match self.controls_in() {
                Some("root") => self.draw_buttons(em)?,
                Some("fullbar") => self.draw_full_bar(em)?,
                _ => {}
            }
            if self.decorations == Decorations::Overlay {
                self.draw_handle(em)?;
            }
            self.draw_remote(em)?;
            for (name, props) in self.grips() {
                em.upsert("view", &part(name), &props)?;
            }
            Ok(())
        })
    }

    /// The view that the app draws into. What is in it stays there if it isn't an answer to `?expand`.
    pub fn put_content<W: Write>(
        &self,
        em: &mut Emitter<W>,
        props: &[Prop],
        is_answer: bool,
    ) -> io::Result<()> {
        let id = format!("{}-content", self.prefix);
        if !is_answer {
            return em.upsert("view", &id, props);
        }
        em.upsert_with("view", &id, props, |em| {
            em.slot_push("_")?;
            em.pop()
        })
    }

    pub fn draw_marks<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        for (name, class) in self.marks() {
            // As the frame that they are on, below the buttons
            let props = [class, Prop::val("order", "-1")];
            em.upsert("view", &format!("{}-{name}", self.prefix), &props)?;
        }
        self.draw_labels(em)
    }

    /// What one can resize it with, with their props. In some themes, only the corners are for that, and
    /// what is between them moves the window.
    pub fn grips(&self) -> Vec<(&'static str, [Prop; 8])> {
        let is_framed = !self.is_sheet() && !self.is_undecorated();
        if !self.can_resize() || !is_framed || self.mode != Mode::Floating {
            return Vec::new();
        }
        // A tab isn't a part of what one resizes.
        let above = if self.has_tab() {
            self.title_bar()
        } else {
            0.0
        };
        let (w, h) = (self.size.w, self.size.h + self.bar() - above);
        let outside = match self.has_frame() {
            true => self.look.frame().0.max(self.look.frame_bottom()).max(GRIP),
            false => GRIP,
        };
        // Corners are larger then, but only in the frame, as they are below what is in it.
        let is_moved = self.look.frame_moves();
        let (corner, order) = match is_moved {
            true => (CORNER, "-1"),
            false => (GRIP, "0"),
        };
        let grips = GRIPS.into_iter().map(|(name, cursor)| {
            let edges = Edges::parse(name);
            let cursor = match is_moved && !edges.is_corner() {
                true => "default",
                false => cursor,
            };
            // Most of it is outside, where it doesn't cover any content. With a frame, that is enough at
            // the top, as the buttons there are small.
            let along = |before: bool, after: bool, size: f64, start: f64| match (before, after) {
                _ if is_moved && before && edges.is_corner() => (-outside, outside + corner),
                _ if is_moved && after && edges.is_corner() => (size - corner, corner + outside),
                (true, _) => (-outside, outside + start),
                (_, true) => (size - GRIP / 2.0, outside + GRIP / 2.0),
                _ => (corner, (size - corner * 2.0).max(0.0)),
            };
            let top = if self.has_frame() { 0.0 } else { GRIP / 2.0 };
            let (x, width) = along(edges.left, edges.right, w, GRIP / 2.0);
            let (y, height) = along(edges.top, edges.bottom, h, top);
            let props = [
                Prop::val("class", format!("absolute{}", self.above_tab())),
                length("left", x),
                length("top", y + above),
                length("width", width),
                length("height", height),
                Prop::val("cursor", cursor),
                Prop::val("events", "pointerdown"),
                Prop::val("order", order),
            ];
            (name, props)
        });
        grips.collect()
    }
}

/// What a window looks like behind all that is in it
pub fn window_skin(is_active: bool) -> &'static str {
    match is_active {
        true => "skin-window skin-window-active",
        false => "skin-window",
    }
}

pub fn length(name: &'static str, value: f64) -> Prop {
    Prop::val(name, format!("{value}"))
}

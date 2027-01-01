//! Where the dock is, when it hides, and where minimized windows are in it.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::localized::is_mirrored;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, flag_if};
use byo_kit::props::get;

use crate::screens::On;
use crate::taskbar::StartLook;
use crate::{Item, Launcher, Object, draw, is, taskbar, text};

/// Something in the dock: 44 pixels, with 4 at each side, and 8 above and below, where the dot is. Themes can have
/// others, see [`Tiles`].
const TILE: (f64, f64) = (52.0, 60.0);
const ICON: f64 = 44.0;
const AROUND: f64 = 4.0;
/// A window that is minimized is wider, if there is space for that.
const WIDE: f64 = 68.0;
/// Between two of them, a line with its margins, and between them and the edge of the glass
const GAP: f64 = 4.0;
const LINE: f64 = 9.0;
/// That is up to the theme, so it counts only until the size of the glass is known.
const PADDING: f64 = 6.0;
/// More than this makes no sense, and wouldn't fit.
const MOST_PADDING: f64 = 40.0;
/// Between the glass and the edge of the screen
const MARGIN: f64 = 8.0;
/// What the dock takes besides its icons and that
const BESIDE: f64 = 16.0;

/// What a theme can say about that
const SQUARES: std::ops::RangeInclusive<f64> = 48.0..=80.0;
const GAPS: std::ops::RangeInclusive<f64> = 0.0..=8.0;
const MARGINS: std::ops::RangeInclusive<f64> = 0.0..=16.0;

/// How long the pointer has to be at the edge until the dock comes, and how long it stays
const COMES: Duration = Duration::from_millis(150);
const STAYS: Duration = Duration::from_millis(500);
/// How long it takes to do that, in milliseconds
const SLIDES: u32 = 220;
/// How long nothing in the dock moves slowly after the dock itself is somewhere else
const RESTS: Duration = Duration::from_millis(300);

/// Windows in the full screen are above 600000.
const ORDER: i64 = 550_000;
const BELOW_BAR: i64 = 548_000;
const PANELS: i64 = 545_000;
const ABOVE: i64 = 100_000;
/// Above the windows that are drawn in the dock, which are always above those in the full screen
const COVERS: i64 = 653_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Side {
    #[default]
    Bottom,
    Left,
    Right,
    /// Below the menu bar. Only a taskbar can be there.
    Top,
}

impl Side {
    pub fn parse(name: &str) -> Self {
        match name {
            "left" => Self::Left,
            "right" => Self::Right,
            "top" => Self::Top,
            _ => Self::Bottom,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Bottom => "bottom",
            Self::Left => "left",
            Self::Right => "right",
            Self::Top => "top",
        }
    }

    /// Whether what is there is in a row, not in a column
    pub fn is_level(self) -> bool {
        matches!(self, Self::Bottom | Self::Top)
    }
}

/// How large all that is in the dock is, and how much is between two of them
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tiles {
    pub size: (f64, f64),
    pub gap: f64,
    /// Between the dock and the edge of the screen
    pub margin: f64,
    /// The theme wants squares, where the dot is in a corner of its own instead of below the icon.
    pub is_square: bool,
}

impl Default for Tiles {
    fn default() -> Self {
        Self {
            size: TILE,
            gap: GAP,
            margin: MARGIN,
            is_square: false,
        }
    }
}

impl Tiles {
    /// With `dock-tile`, `dock-gap` and `dock-margin` of a theme
    fn new(square: Option<f64>, gap: Option<f64>, margin: Option<f64>) -> Self {
        let square = square.filter(|s| SQUARES.contains(s));
        Self {
            size: square.map_or(TILE, |s| (s, s)),
            gap: gap.filter(|g| GAPS.contains(g)).unwrap_or(GAP),
            margin: margin.filter(|m| MARGINS.contains(m)).unwrap_or(MARGIN),
            is_square: square.is_some(),
        }
    }

    /// Between the icon and what is above and below it in its tile
    pub fn above(&self) -> f64 {
        (self.size.1 - ICON) / 2.0
    }

    /// Between the icon and the sides of its tile
    pub fn around(&self) -> f64 {
        match self.is_square {
            true => (self.size.0 - ICON) / 2.0,
            false => AROUND,
        }
    }

    /// What there is at the left and right of all icons together, so that it is as much as above and below them. Tiles
    /// that are squares fill the dock.
    pub fn beside(&self) -> f64 {
        self.above() - self.around()
    }

    /// There is no space for lines if everything touches.
    pub fn has_lines(&self) -> bool {
        self.gap > 0.0
    }

    /// How much space a dock with them takes at a side of the screen
    fn space(&self, side: Side) -> f64 {
        BESIDE
            + self.margin
            + match side.is_level() {
                true => self.size.1,
                false => self.size.0 + 2.0 * self.beside(),
            }
    }
}

/// Left, top, width and height
pub type Area = [f64; 4];

#[derive(Default)]
pub struct Place {
    pub on: On,
    /// It was on one of several screens when it was drawn last.
    was_on: bool,
    pub side: Side,
    /// What someone has chosen, or nothing if that is up to the theme. A dock isn't at the top.
    wanted: Option<Side>,
    /// If there is a taskbar instead of the dock: how thick it is
    pub taskbar: Option<f64>,
    pub tiles: Tiles,
    /// There is neither, and minimized windows are icons on the desktop. See `icons.rs`.
    pub has_icons: bool,
    /// The menu with all apps touches the taskbar.
    pub is_flush: bool,
    /// How much space the menu bar takes above that
    pub below: f64,
    /// It is only there if the pointer is at the edge.
    pub hides: bool,
    /// There is nothing behind its icons.
    pub is_bare: bool,
    /// Minimized windows are only in the icon of their app.
    pub into_app: bool,
    is_revealed: bool,
    comes_at: Option<Instant>,
    goes_at: Option<Instant>,
    /// Where the dock is, as it was sent
    sent: String,
    /// Where windows go, by their numbers
    places: BTreeMap<usize, Vec<Prop>>,
    covers: BTreeMap<usize, Cover>,
    /// Between the glass and what is in it, once that is known
    padding: Option<f64>,
    /// What everything depends on that is in the dock: its side, the size of the screen, and the padding
    drawn: Option<(Side, f64, f64, f64)>,
    pub(crate) rests_until: Option<Instant>,
    /// How far away the dock was when it was drawn last
    away: (f64, f64),
}

impl Place {
    fn padding(&self) -> f64 {
        self.padding.unwrap_or(PADDING)
    }

    pub fn is_dock(&self) -> bool {
        self.taskbar.is_none() && !self.has_icons
    }

    /// How much space it takes at its side of the screen
    pub fn space(&self) -> f64 {
        match (self.taskbar, self.side) {
            // Windows go over them.
            (None, Side::Top) if self.has_icons => self.below,
            (None, _) if self.has_icons => 0.0,
            (None, side) => self.tiles.space(side),
            (Some(thick), Side::Top) => self.below + thick,
            (Some(thick), _) => thick,
        }
    }

    /// It comes although it hides, until then.
    pub fn reveal(&mut self, until: Instant) {
        (self.is_revealed, self.goes_at) = (true, Some(until));
    }

    /// The dock has just got somewhere else, and all that is in it has to be there at once.
    pub fn is_resting(&self) -> bool {
        self.rests_until.is_some()
    }

    /// The glass has another size. Themes have borders and padding of their own.
    pub fn measure(&mut self, width: Option<f64>, height: Option<f64>) {
        if self.taskbar.is_some() {
            return;
        }
        let across = match self.side.is_level() {
            true => height.map(|h| h - self.tiles.size.1),
            false => width.map(|w| w - self.tiles.size.0 - 2.0 * self.tiles.beside()),
        };
        // It may still be that of the glass at another side.
        let padding = across.map(|a| a / 2.0);
        self.padding = padding
            .filter(|p| (0.0..=MOST_PADDING).contains(p))
            .or(self.padding);
    }
}

/// What is over a window in the dock
#[derive(Debug, Clone, PartialEq)]
pub struct Cover {
    pub area: Area,
    pub icon: String,
    moved: (f64, f64),
    screen: Option<String>,
}

/// Something in the dock, in the order in which it is there
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Slot {
    Other,
    Line,
    /// With its number in the list of apps
    App(usize),
    Mini(usize),
}

impl Slot {
    pub fn length(self, side: Side, tiles: &Tiles) -> f64 {
        match self {
            Self::Line if tiles.has_lines() => LINE,
            Self::Line => 0.0,
            Self::Mini(_) if side.is_level() && !tiles.is_square => WIDE + 2.0 * AROUND,
            _ if side.is_level() => tiles.size.0,
            _ => tiles.size.1,
        }
    }
}

/// Where the pictures of all of them are on a screen of this size. The layout puts them there, once
/// nothing moves any more.
fn pictures(
    slots: &[Slot],
    side: Side,
    (width, height): (f64, f64),
    padding: f64,
    tiles: &Tiles,
) -> Vec<(Slot, Area)> {
    let (around, above) = (tiles.around(), tiles.above());
    let lengths = slots.iter().map(|s| s.length(side, tiles));
    let all = lengths.sum::<f64>() + tiles.gap * slots.len().saturating_sub(1) as f64;
    let screen = if side.is_level() { width } else { height };
    let mut at = ((screen - all) / 2.0).round();
    let mut found = Vec::new();
    for slot in slots {
        let length = slot.length(side, tiles);
        let start = at + if side.is_level() { around } else { above };
        let area = match side {
            Side::Bottom | Side::Top => {
                let top = height - tiles.margin - padding - tiles.size.1 + above;
                [start, top, length - 2.0 * around, ICON]
            }
            Side::Left => {
                let left = tiles.margin + padding + tiles.beside() + around;
                [left, start, ICON, ICON]
            }
            Side::Right => {
                let glass = width - tiles.margin - padding;
                let left = glass - tiles.beside() - tiles.size.0 + around;
                [left, start, ICON, ICON]
            }
        };
        found.push((*slot, area));
        at += length + tiles.gap;
    }
    found
}

impl Launcher {
    pub fn manager(&self) -> Option<&Object> {
        self.tree.objects_of_type("window-manager").pop()
    }

    pub fn is_desktop_shown(&self) -> bool {
        self.manager_says("desktop-shown")
    }

    /// Whether the window daemon says something about what is shown on our screens. It is always about those that someone uses.
    fn manager_says(&self, what: &str) -> bool {
        self.manager()
            .is_some_and(|m| is(m, what) && self.is_ours(m))
    }

    /// Ask the window daemon for something that is about all windows.
    pub fn ask_windows(&self, message: &str, seat: Option<&str>) {
        let Some(manager) = self.manager().map(|m| m.id.clone()) else {
            return;
        };
        let seat = seat.map(|s| val("seat", s));
        self.out
            .batch(|em| em.message(message, &manager, seat.as_slice()));
    }

    fn is_full(&self) -> bool {
        let spaces = self.tree.objects_of_type("space");
        let on = &self.place.on;
        let is_here = |s: &&&Object| match on.is_one_of_several() {
            true => is(s, "shown") && on.has(text(s, "screen")),
            false => is(s, "current"),
        };
        let current = spaces.iter().find(is_here);
        !self.manager_says("overview") && current.is_some_and(|s| !text(s, "window").is_empty())
    }

    /// Where something goes that opens from the dock: in front of windows, but not of the dock
    pub fn panel_order(&self) -> Prop {
        let above = if self.is_full() { ABOVE } else { 0 };
        val("order", (PANELS + above).to_string())
    }

    fn can_hide(&self) -> bool {
        !self.place.has_icons && (self.place.hides || self.is_full())
    }

    /// Minimized windows that have a place of their own, with their numbers
    pub fn minis(&mut self) -> Vec<(usize, String)> {
        let has_place = !self.place.into_app && self.place.taskbar.is_none();
        if !has_place && !self.place.has_icons {
            return Vec::new();
        }
        let mut windows = self.tree.objects_of_type("window-info");
        windows
            .retain(|w| is(w, "minimized") && text(w, "parent").is_empty() && !is(w, "unlisted"));
        windows.retain(|w| self.is_ours(w));
        let ids: Vec<String> = windows.iter().map(|w| w.id.clone()).collect();
        let numbered = ids.into_iter().map(|id| (self.number(&id), id));
        let mut numbered: Vec<_> = numbered.collect();
        numbered.sort_unstable();
        numbered
    }

    /// Someone has changed where the dock is or what it does.
    pub fn set_place(&mut self, name: &str, value: &str) {
        match name {
            "dock-position" => {
                self.place.wanted = (value != "auto").then(|| Side::parse(value));
            }
            "dock-autohide" => self.place.hides = value == "true",
            "dock-background" => self.place.is_bare = value == "false",
            "dock-minimize" => self.place.into_app = value == "true",
            "dock-previews" => {
                self.preview.is_off = value == "false";
                return;
            }
            _ if self.taskbar.set(name, value) => {}
            _ => return,
        }
        self.choose_look();
        self.close_stack();
        self.reserve();
    }

    /// Whether there is a dock or a taskbar, and where. If nobody has chosen, that is up to the theme. Returns whether
    /// something has changed.
    pub fn choose_look(&mut self) -> bool {
        let appearance = self.tree.objects_of_type("appearance").pop();
        let hint = |name| appearance.map_or("", |a| text(a, name));
        let is_taskbar = self.taskbar.is_wanted(hint("dock-look"));
        let has_icons = self.taskbar.wants_icons(hint("dock-look"));
        let height = hint("taskbar-height").parse().ok();
        let size = |name| hint(name).parse().ok();
        let tiles = Tiles::new(size("dock-tile"), size("dock-gap"), size("dock-margin"));
        let start = StartLook::parse(hint("start-look"));
        let is_flush = is_taskbar && hint("panel-look") == "taskbar";
        let wanted = self.place.wanted;
        let side = match wanted.unwrap_or_else(|| Side::parse(hint("dock-side"))) {
            Side::Top if !is_taskbar && !has_icons => Side::Bottom,
            side => side,
        };
        let has_main = self.has_main();
        // The menu bar is on every screen, or only says which one it is on if there are several.
        let is_here = |r: &&Object| {
            let screen = text(r, "screen");
            !is(r, "dock") && (screen.is_empty() && has_main || self.place.on.has(screen))
        };
        let others = self.tree.objects_of_type("reserve").into_iter();
        let tops = others.filter(is_here);
        let tops = tops.filter_map(|r| text(r, "top").parse::<f64>().ok());
        let below = match is_taskbar || has_icons {
            true => tops.fold(0.0, f64::max),
            false => 0.0,
        };
        let taskbar = is_taskbar.then(|| taskbar::thickness(side, height));
        let has_other_start = self.set_start_look(start);
        let place = &mut self.place;
        let old = (place.side, place.taskbar, place.has_icons, place.below);
        let is_new = old != (side, taskbar, has_icons, below)
            || has_other_start
            || place.is_flush != is_flush
            || place.tiles != tiles;
        place.is_flush = is_flush;
        place.tiles = tiles;
        (place.side, place.taskbar, place.below) = (side, taskbar, below);
        place.has_icons = has_icons;
        is_new
    }

    /// There is a home screen instead of all this, so nothing of it stays.
    pub fn leave_dock(&mut self, page: &mut Page) {
        self.preview.cancel();
        self.draw_preview(&[], &[], page);
        self.place.has_icons = false;
        self.draw_icons(page);
        self.leave_desktop(page);
        let place = &mut self.place;
        for number in place.places.keys() {
            page.remove("dock-place", &format!("spot-{number}"));
        }
        for number in place.covers.keys() {
            page.remove("view", &format!("cover-{number}"));
        }
        for view in ["edge", "tasks"] {
            if place.sent.contains(&format!("+view {view} ")) {
                page.remove("view", view);
            }
        }
        place.on.forget(page);
        page.remove("view", "bar");
        page.remove("reserve", "space");
        // What people have chosen is still so.
        let old = std::mem::take(place);
        self.place = Place {
            wanted: old.wanted,
            hides: old.hides,
            is_bare: old.is_bare,
            into_app: old.into_app,
            ..Place::default()
        };
        self.taskbar.forget();
        self.tell_status(page);
        self.dock.clear();
        self.carried = None;
        (self.hovered, self.hovered_stack, self.hovered_mini) = (None, None, None);
        (self.is_all_hovered, self.is_continuing_hovered) = (false, false);
    }

    pub fn reserve(&self) {
        if self.home.is_on {
            return;
        }
        let side = self.place.side;
        let space = match self.place.hides || self.place.has_icons {
            true => val("side", side.name()),
            false => val(side.name(), self.place.space().to_string()),
        };
        let mut props = vec![space, flag("dock")];
        if self.place.has_icons {
            // Only for files on the desktop
            props.push(val("icons", self.icons_take().to_string()));
        }
        if self.covers_desktop() {
            props.push(flag("covers-desktop"));
        }
        props.extend(self.place.on.prop());
        self.out.batch(|em| em.upsert("reserve", "space", &props));
    }

    /// What is under the pointer in the direction of the dock, from where that begins
    pub fn along(&self, props: &[Prop]) -> f64 {
        let (x, y) = self.place.on.corner;
        let (name, start) = match self.place.side {
            Side::Bottom | Side::Top => ("client-x", x),
            _ => ("client-y", y),
        };
        let at = get(props, name).and_then(|at| at.parse::<f64>().ok());
        let at = at.map_or(0.0, |at| at - start);
        match self.place.side.is_level() && is_mirrored() {
            true => self.width - at,
            false => at,
        }
    }

    /// The pointer is at the edge or on the dock, or has left it. Returns whether it was that.
    pub fn place_event(&mut self, kind: &str, view: &str, now: Instant) -> bool {
        let place = &mut self.place;
        match (kind, view) {
            ("pointerenter", "edge") => {
                (place.comes_at, place.goes_at) = (Some(now + COMES), None);
            }
            ("pointerleave", "edge") => {
                // The pointer may go on to the dock.
                (place.comes_at, place.goes_at) = (None, Some(now + STAYS));
            }
            // A finger doesn't wait there.
            ("pointerdown", "edge") => {
                (place.comes_at, place.goes_at) = (Some(now), Some(now + 6 * STAYS));
            }
            ("pointerenter", "glass" | "tasks") => place.goes_at = None,
            // They are in front of it. Someone else needs to know, too.
            ("pointerenter", _) if view.starts_with("cover-") => {
                place.goes_at = None;
                return false;
            }
            ("pointerleave", _) if view.starts_with("cover-") => {
                place.goes_at = Some(now + STAYS);
                return false;
            }
            ("pointerleave", "glass" | "tasks") => place.goes_at = Some(now + STAYS),
            _ => return false,
        }
        true
    }

    pub fn next_move(&self) -> Option<Instant> {
        let place = &self.place;
        let times = [
            place.comes_at,
            place.goes_at,
            place.rests_until,
            self.settles_until,
            place.on.comes_at(),
            self.preview.next(),
        ];
        times.into_iter().flatten().min()
    }

    /// The dock comes or goes if it is time.
    pub fn move_dock(&mut self, now: Instant) {
        self.settle(now);
        self.preview.tick(now);
        if self.place.comes_at.is_some_and(|at| at <= now) {
            (self.place.comes_at, self.place.is_revealed) = (None, true);
        }
        if self.place.goes_at.is_some_and(|at| at <= now) {
            // Something of it is open.
            let is_open = self.menu.is_some() || self.stack.is_some() || self.is_open;
            let is_open = is_open || self.preview.open.is_some() || self.status.is_used;
            let stays = is_open || self.is_carrying();
            self.place.goes_at = stays.then(|| now + STAYS);
            self.place.is_revealed = stays;
        }
        if !self.can_hide() {
            (self.place.is_revealed, self.place.goes_at) = (false, None);
        }
    }

    /// It is out of the way. One sees it as long as the menu with all apps is open.
    pub fn is_hidden(&self) -> bool {
        self.can_hide() && !self.place.is_revealed && !self.is_open
    }

    /// Find out if the dock has got somewhere else. This comes before it is drawn.
    pub fn notice_place(&mut self, now: Instant) {
        let place = &mut self.place;
        let is = Some((place.side, self.width, self.height, place.padding()));
        if place.drawn != is {
            place.drawn = is;
            place.rests_until = Some(now + RESTS);
        } else if place.rests_until.is_some_and(|at| at <= now) {
            place.rests_until = None;
        }
    }

    /// Put the dock where it should be now, and say where windows go in it.
    pub fn draw_place(&mut self, items: &[Item], minis: &[(usize, String)], page: &mut Page) {
        let side = self.place.side;
        let can_hide = self.can_hide();
        let is_hidden = self.is_hidden();
        let above = if self.is_full() && !is_hidden {
            ABOVE
        } else {
            0
        };
        let far = if is_hidden {
            self.place.space() + 8.0
        } else {
            0.0
        };
        let (x, y) = match side {
            Side::Bottom => (0.0, far),
            // Not -0, which is written like that
            Side::Left => (0.0 - far, 0.0),
            Side::Right => (far, 0.0),
            Side::Top => (0.0, 0.0 - far),
        };
        let slides = format!("translate-x {SLIDES}ms ease-out, translate-y {SLIDES}ms ease-out");
        let moved = |order: i64| {
            [
                val("order", order.to_string()),
                val("translate-x", format!("{x}")),
                val("translate-y", format!("{y}")),
                val("transition", &*slides),
            ]
        };
        // What opens from the menu bar is in front of a taskbar right below it.
        let is_below_bar = side == Side::Top && self.place.below > 0.0;
        let order = if is_below_bar { BELOW_BAR } else { ORDER };
        let mut own = moved(order + above).to_vec();
        own.extend(self.place.on.prop());
        if std::mem::replace(&mut self.place.was_on, self.place.on.is_one_of_several())
            && !self.place.was_on
        {
            own.push(Prop::remove("screen"));
        }
        self.draw_bar(can_hide, &own, page);

        // Windows in the dock move together with it.
        let was_away = std::mem::replace(&mut self.place.away, (x, y));
        let takes = match self.place.is_resting() {
            true => None,
            false if was_away != (x, y) => Some(SLIDES),
            false => Some(draw::GROWS),
        };
        let pictures = self.pictures(items, minis).into_iter();
        let pictures: Vec<_> = pictures
            .map(|(slot, area)| (slot, self.seen(area)))
            .collect();
        // Windows are in the plane of all screens.
        let corner = self.place.on.corner;
        let far = (x + corner.0, y + corner.1);
        let mut places = BTreeMap::new();
        let mut covers = BTreeMap::new();
        for (i, item) in items.iter().enumerate() {
            let of_app = pictures.iter().find(|(s, _)| *s == Slot::App(i));
            let of_app = of_app.map(|(_, area)| *area).unwrap_or_default();
            for id in &item.windows {
                let area = match self.place.taskbar {
                    Some(_) => self.task_area(id),
                    None if self.place.has_icons => self.icon_area(id),
                    None => of_app,
                };
                if let Some(window) = self.tree.get(id).map(|w| text(w, "window").to_owned()) {
                    let number = self.number(id);
                    places.insert(number, place(&window, area, far, false));
                }
            }
        }
        // Icons on the desktop aren't pictures of windows, so nothing is over them.
        let in_dock: &[(usize, String)] = if self.place.has_icons { &[] } else { minis };
        for (number, id) in in_dock {
            let area = pictures.iter().find(|(s, _)| *s == Slot::Mini(*number));
            let Some((_, area)) = area else {
                continue;
            };
            let Some(window) = self.tree.get(id) else {
                continue;
            };
            places.insert(*number, place(text(window, "window"), *area, far, true));
            let app = self.app_of(window);
            let icon = app.or(Some(window)).map(|o| text(o, "icon"));
            let cover = Cover {
                area: *area,
                icon: icon.unwrap_or_default().to_owned(),
                moved: (x, y),
                screen: self.place.on.id().map(str::to_owned),
            };
            covers.insert(*number, cover);
        }
        // They have to be drawn for that, wherever they are.
        for id in self.previewed(items) {
            if let Some(props) = places.get_mut(&self.number(&id)) {
                props.push(flag("draws"));
            }
        }
        for (number, props) in &places {
            if self.place.places.get(number) != Some(props) {
                let mut props = props.clone();
                let takes = takes.filter(|_| props.iter().any(|p| p.key() == "shows"));
                props.extend(takes.map(|ms| val("takes", ms.to_string())));
                page.put("dock-place", &format!("spot-{number}"), &props);
            }
        }
        for number in self.place.places.keys() {
            if !places.contains_key(number) {
                page.remove("dock-place", &format!("spot-{number}"));
            }
        }
        for number in self.place.covers.keys() {
            if !covers.contains_key(number) {
                page.remove("view", &format!("cover-{number}"));
            }
        }
        for (number, cover) in &covers {
            if self.place.covers.get(number) != Some(cover) {
                let mut props = moved(COVERS);
                let mut moves = format!("{slides}, opacity {}ms ease-out", draw::GROWS);
                if let Some(ms) = takes {
                    moves += &format!(", left {ms}ms ease-out, top {ms}ms ease-out");
                }
                props[3] = val("transition", moves);
                let mut props = props.to_vec();
                props.extend(self.place.on.prop());
                draw::cover(*number, cover, &props).draw(page);
            }
        }
        (self.place.places, self.place.covers) = (places, covers);
    }

    fn draw_bar(&mut self, can_hide: bool, moved: &[Prop], page: &mut Page) {
        let mut own = Page::new(());
        let (side, below) = (self.place.side, self.place.below);
        match self.place.taskbar {
            Some(thick) => taskbar::bar(side, thick, below, moved, &mut own),
            None => draw::bar(side, self.place.is_bare, &self.place.tiles, moved, &mut own),
        }
        if self.place.has_icons {
            own.patch("layer", "glass", &[val("class", "hidden")]);
        }
        if can_hide {
            draw::edge("edge", side, self.place.on.prop(), &mut own);
            if side == Side::Top {
                let class = format!("absolute left-0 top-[{below}px] w-full h-[3px]");
                own.patch("view", "edge", &[val("class", class)]);
            }
        }
        // It is only text, and always valid.
        let new = String::from_utf8_lossy(&own.commands).into_owned();
        if new == self.place.sent {
            return;
        }
        if self.place.sent.contains("+view edge ") && !can_hide {
            page.remove("view", "edge");
        }
        if self.place.sent.contains("+view tasks ") && self.place.taskbar.is_none() {
            page.remove("view", "tasks");
            self.taskbar.forget();
        }
        page.commands.extend(new.bytes());
        self.place.sent = new;
    }

    /// Where the first thing in the dock is along it, which is the button for all apps
    pub fn first_place(&mut self) -> f64 {
        if self.place.taskbar.is_some() {
            return self.start_place();
        }
        if self.place.has_icons {
            return self.first_icon();
        }
        let (items, minis) = (self.items(), self.minis());
        let side = self.place.side;
        let all = self.pictures(&items, &minis);
        let first = all.first().map_or([0.0; 4], |(_, area)| *area);
        let start = if side.is_level() { first[0] } else { first[1] };
        start + ICON / 2.0
    }

    /// Where all that is in the dock is on the screen
    fn pictures(&self, items: &[Item], minis: &[(usize, String)]) -> Vec<(Slot, Area)> {
        let slots = self.slots(items, minis);
        let size = (self.width, self.height);
        let Place { side, tiles, .. } = &self.place;
        pictures(&slots, *side, size, self.place.padding(), tiles)
    }

    /// Where something is on the screen that is in a dock or taskbar below or above everything: in Arabic and Hebrew, those
    /// begin at the right, and everything here is measured from there.
    pub fn seen(&self, [x, y, width, height]: Area) -> Area {
        let x = match self.place.side.is_level() && is_mirrored() {
            true => self.width - x - width,
            false => x,
        };
        [x, y, width, height]
    }

    /// Where the middle of an app is along the dock
    pub fn app_place(&self, items: &[Item], minis: &[(usize, String)], app: usize) -> f64 {
        let all = self.pictures(items, minis);
        let area = all.iter().find(|(s, _)| *s == Slot::App(app));
        let [x, y, width, height] = area.map(|(_, area)| *area).unwrap_or_default();
        match self.place.side.is_level() {
            true => x + width / 2.0,
            false => y + height / 2.0,
        }
    }

    /// All that is in the dock, in the same order as in `draw::dock`
    fn slots(&self, items: &[Item], minis: &[(usize, String)]) -> Vec<Slot> {
        let mut slots = vec![Slot::Other];
        let mut was_kept = true;
        for (i, item) in items.iter().enumerate() {
            if was_kept && !item.is_kept {
                was_kept = false;
                slots.push(Slot::Line);
            }
            slots.push(Slot::App(i));
        }
        if self.continuing().is_some() {
            slots.extend([Slot::Line, Slot::Other]);
        }
        if !minis.is_empty() || !self.stacks.is_empty() {
            slots.push(Slot::Line);
        }
        slots.extend(minis.iter().map(|(number, _)| Slot::Mini(*number)));
        slots.extend(self.stacks.iter().map(|_| Slot::Other));
        slots
    }
}

/// The props of a `dock-place`. While the dock is hidden, it is `moved` away.
fn place(window: &str, area: Area, moved: (f64, f64), shows: bool) -> Vec<Prop> {
    let [x, y, width, height] = area;
    let mut props = vec![val("window", window)];
    let numbers = [
        ("x", x + moved.0),
        ("y", y + moved.1),
        ("width", width),
        ("height", height),
    ];
    props.extend(numbers.map(|(name, value)| val(name, format!("{value}"))));
    flag_if(&mut props, "shows", shows);
    props
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_everything_is() {
        let slots = [Slot::Other, Slot::App(0), Slot::Line, Slot::Mini(4)];
        let screen = (1000.0, 800.0);
        let usual = Tiles::default();
        let pictures =
            |slots: &[Slot], side, screen, padding| pictures(slots, side, screen, padding, &usual);
        let all = pictures(&slots, Side::Bottom, screen, 6.0);
        // The same is above and below them, with 8 and 6 to the edges of the glass, which is 8 from that of the screen.
        assert_eq!(all[0].1[1] - (800.0 - 8.0 - 72.0), 14.0);
        assert_eq!(800.0 - 8.0 - (all[0].1[1] + 44.0), 14.0);
        // 52 + 52 + 9 + 76, and 4 between them, in the middle
        assert_eq!(all[0].1, [404.0, 734.0, 44.0, 44.0]);
        assert_eq!(all[1].1, [460.0, 734.0, 44.0, 44.0]);
        assert_eq!(all[3], (Slot::Mini(4), [529.0, 734.0, 68.0, 44.0]));
        // From the top to the bottom, and as far from the edge
        let all = pictures(&slots, Side::Left, screen, 6.0);
        assert_eq!(all[1].1[0], 8.0 + 14.0);
        assert_eq!(all[1].1[1] - all[0].1[1], 64.0);
        let all = pictures(&slots, Side::Right, screen, 6.0);
        assert_eq!(all[0].1[0] + 44.0, 1000.0 - 8.0 - 14.0);
        // A theme without any space around them
        let all = pictures(&slots, Side::Bottom, screen, 0.0);
        assert_eq!(all[0].1, [404.0, 740.0, 44.0, 44.0]);
        assert_eq!(usual.space(Side::Bottom), 84.0);
        assert_eq!(usual.space(Side::Left), 84.0);
    }

    #[test]
    fn tiles_that_touch() {
        let tiles = Tiles::new(Some(64.0), Some(0.0), None);
        let slots = [Slot::Other, Slot::App(0), Slot::Line, Slot::Mini(4)];
        let all = pictures(&slots, Side::Right, (1000.0, 800.0), 0.0, &tiles);
        // Three with 64 pixels each, and nothing for the line
        assert_eq!(all[0].1, [938.0, 314.0, 44.0, 44.0]);
        assert_eq!(all[1].1[1], 378.0);
        assert_eq!(all[3].1, [938.0, 442.0, 44.0, 44.0]);
        assert_eq!(tiles.space(Side::Right), 88.0);
        let flush = Tiles::new(Some(64.0), Some(0.0), Some(0.0));
        let all = pictures(&slots, Side::Right, (1000.0, 800.0), 0.0, &flush);
        assert_eq!(all[0].1[0], 946.0);
        assert_eq!(flush.space(Side::Right), 80.0);
        // What makes no sense doesn't count.
        assert_eq!(
            Tiles::new(Some(500.0), Some(-3.0), Some(99.0)),
            Tiles::default()
        );
    }
}

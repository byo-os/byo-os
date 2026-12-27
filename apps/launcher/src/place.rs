//! Where the dock is, when it hides, and where minimized windows are in it.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, flag_if};
use byo_kit::props::get;

use crate::{Item, Launcher, Object, draw, is, text};

/// Something in the dock: 44 pixels, with 4 around it, and the dot below
const TILE: (f64, f64) = (52.0, 60.0);
const ICON: f64 = 44.0;
const AROUND: f64 = 4.0;
/// A window that is minimized is wider, if there is space for that.
const WIDE: f64 = 68.0;
/// Between two of them, a line with its margins, and between them and the edge of the glass
pub const GAP: f64 = 4.0;
const LINE: f64 = 9.0;
/// That is up to the theme, so it counts only until the size of the glass is known.
const PADDING: f64 = 6.0;
/// More than this makes no sense, and wouldn't fit.
const MOST_PADDING: f64 = 40.0;
/// Between the glass and the edge of the screen
const MARGIN: f64 = 8.0;

/// How long the pointer has to be at the edge until the dock comes, and how long it stays
const COMES: Duration = Duration::from_millis(150);
const STAYS: Duration = Duration::from_millis(500);
/// How long it takes to do that, in milliseconds
const SLIDES: u32 = 220;
/// How long nothing in the dock moves slowly after the dock itself is somewhere else
const RESTS: Duration = Duration::from_millis(300);

/// Windows in the full screen are above 600000.
const ORDER: i64 = 550_000;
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
}

impl Side {
    pub fn parse(name: &str) -> Self {
        match name {
            "left" => Self::Left,
            "right" => Self::Right,
            _ => Self::Bottom,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Bottom => "bottom",
            Self::Left => "left",
            Self::Right => "right",
        }
    }

    pub fn is_bottom(self) -> bool {
        self == Self::Bottom
    }

    /// How much space the dock takes there
    pub fn space(self) -> u32 {
        if self.is_bottom() { draw::HEIGHT } else { 76 }
    }
}

/// Left, top, width and height
type Area = [f64; 4];

#[derive(Default)]
pub struct Place {
    pub side: Side,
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

    /// The dock has just got somewhere else, and all that is in it has to be there at once.
    pub fn is_resting(&self) -> bool {
        self.rests_until.is_some()
    }

    /// The glass has another size. Themes have borders and padding of their own.
    pub fn measure(&mut self, width: Option<f64>, height: Option<f64>) {
        let across = match self.side.is_bottom() {
            true => height.map(|h| h - TILE.1),
            false => width.map(|w| w - TILE.0),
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
    pub fn length(self, side: Side) -> f64 {
        match self {
            Self::Line => LINE,
            Self::Mini(_) if side.is_bottom() => WIDE + 2.0 * AROUND,
            _ if side.is_bottom() => TILE.0,
            _ => TILE.1,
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
) -> Vec<(Slot, Area)> {
    let lengths = slots.iter().map(|s| s.length(side));
    let all = lengths.sum::<f64>() + GAP * slots.len().saturating_sub(1) as f64;
    let screen = if side.is_bottom() { width } else { height };
    let mut at = ((screen - all) / 2.0).round();
    let mut found = Vec::new();
    for slot in slots {
        let length = slot.length(side);
        let start = at + AROUND;
        let area = match side {
            Side::Bottom => {
                let top = height - MARGIN - padding - TILE.1 + AROUND;
                [start, top, length - 2.0 * AROUND, ICON]
            }
            Side::Left => [MARGIN + padding + AROUND, start, ICON, ICON],
            Side::Right => {
                let left = width - MARGIN - padding - TILE.0 + AROUND;
                [left, start, ICON, ICON]
            }
        };
        found.push((*slot, area));
        at += length + GAP;
    }
    found
}

impl Launcher {
    fn manager(&self) -> Option<&Object> {
        self.tree.objects_of_type("window-manager").pop()
    }

    pub fn is_desktop_shown(&self) -> bool {
        self.manager().is_some_and(|m| is(m, "desktop-shown"))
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
        let current = spaces.iter().find(|s| is(s, "current"));
        let is_overview = self.manager().is_some_and(|m| is(m, "overview"));
        !is_overview && current.is_some_and(|s| !text(s, "window").is_empty())
    }

    /// Where something goes that opens from the dock: in front of windows, but not of the dock
    pub fn panel_order(&self) -> Prop {
        let above = if self.is_full() { ABOVE } else { 0 };
        val("order", (PANELS + above).to_string())
    }

    fn can_hide(&self) -> bool {
        self.place.hides || self.is_full()
    }

    /// Minimized windows that have a place of their own, with their numbers
    pub fn minis(&mut self) -> Vec<(usize, String)> {
        if self.place.into_app {
            return Vec::new();
        }
        let mut windows = self.tree.objects_of_type("window-info");
        windows
            .retain(|w| is(w, "minimized") && text(w, "parent").is_empty() && !is(w, "unlisted"));
        let ids: Vec<String> = windows.iter().map(|w| w.id.clone()).collect();
        let numbered = ids.into_iter().map(|id| (self.number(&id), id));
        let mut numbered: Vec<_> = numbered.collect();
        numbered.sort_unstable();
        numbered
    }

    /// Someone has changed where the dock is or what it does.
    pub fn set_place(&mut self, name: &str, value: &str) {
        match name {
            "dock-position" => self.place.side = Side::parse(value),
            "dock-autohide" => self.place.hides = value == "true",
            "dock-background" => self.place.is_bare = value == "false",
            "dock-minimize" => self.place.into_app = value == "true",
            _ => return,
        }
        self.close_stack();
        self.reserve();
    }

    pub fn reserve(&self) {
        let side = self.place.side;
        let space = match self.place.hides {
            true => val("side", side.name()),
            false => val(side.name(), side.space().to_string()),
        };
        self.out
            .batch(|em| em.upsert("reserve", "space", &[space, flag("dock")]));
    }

    /// What is under the pointer in the direction of the dock
    pub fn along(&self, props: &[Prop]) -> f64 {
        let name = match self.place.side {
            Side::Bottom => "client-x",
            _ => "client-y",
        };
        let at = get(props, name).and_then(|at| at.parse().ok());
        at.unwrap_or(0.0)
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
            ("pointerenter", "glass") => place.goes_at = None,
            // They are in front of it. Someone else needs to know, too.
            ("pointerenter", _) if view.starts_with("cover-") => {
                place.goes_at = None;
                return false;
            }
            ("pointerleave", _) if view.starts_with("cover-") => {
                place.goes_at = Some(now + STAYS);
                return false;
            }
            ("pointerleave", "glass") => place.goes_at = Some(now + STAYS),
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
        ];
        times.into_iter().flatten().min()
    }

    /// The dock comes or goes if it is time.
    pub fn move_dock(&mut self, now: Instant) {
        self.settle(now);
        if self.place.comes_at.is_some_and(|at| at <= now) {
            (self.place.comes_at, self.place.is_revealed) = (None, true);
        }
        if self.place.goes_at.is_some_and(|at| at <= now) {
            // Something of it is open.
            let is_open = self.menu.is_some() || self.stack.is_some() || self.is_open;
            let stays = is_open || self.is_carrying();
            self.place.goes_at = stays.then(|| now + STAYS);
            self.place.is_revealed = stays;
        }
        if !self.can_hide() {
            (self.place.is_revealed, self.place.goes_at) = (false, None);
        }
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
        // One sees it as long as the menu with all apps is open.
        let is_hidden = can_hide && !self.place.is_revealed && !self.is_open;
        let above = if self.is_full() && !is_hidden {
            ABOVE
        } else {
            0
        };
        let far = if is_hidden {
            f64::from(side.space()) + 8.0
        } else {
            0.0
        };
        let (x, y) = match side {
            Side::Bottom => (0.0, far),
            // Not -0, which is written like that
            Side::Left => (0.0 - far, 0.0),
            Side::Right => (far, 0.0),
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
        self.draw_bar(can_hide, &moved(ORDER + above), page);

        // Windows in the dock move together with it.
        let was_away = std::mem::replace(&mut self.place.away, (x, y));
        let takes = match self.place.is_resting() {
            true => None,
            false if was_away != (x, y) => Some(SLIDES),
            false => Some(draw::GROWS),
        };
        let slots = self.slots(items, minis);
        let size = (self.width, self.height);
        let pictures = pictures(&slots, side, size, self.place.padding());
        let mut places = BTreeMap::new();
        let mut covers = BTreeMap::new();
        for (i, item) in items.iter().enumerate() {
            let area = pictures.iter().find(|(s, _)| *s == Slot::App(i));
            let area = area.map(|(_, area)| *area).unwrap_or_default();
            for id in &item.windows {
                if let Some(window) = self.tree.get(id).map(|w| text(w, "window").to_owned()) {
                    let number = self.number(id);
                    places.insert(number, place(&window, area, (x, y), false));
                }
            }
        }
        for (number, id) in minis {
            let area = pictures.iter().find(|(s, _)| *s == Slot::Mini(*number));
            let Some((_, area)) = area else {
                continue;
            };
            let Some(window) = self.tree.get(id) else {
                continue;
            };
            places.insert(*number, place(text(window, "window"), *area, (x, y), true));
            let app = self.app_of(window);
            let icon = app.or(Some(window)).map(|o| text(o, "icon"));
            let cover = Cover {
                area: *area,
                icon: icon.unwrap_or_default().to_owned(),
                moved: (x, y),
            };
            covers.insert(*number, cover);
        }
        for (number, props) in &places {
            if self.place.places.get(number) != Some(props) {
                let mut props = props.clone();
                let takes = takes.filter(|_| props.iter().any(|p| p.key() == "shows"));
                props.extend(takes.map(|ms| val("takes", ms.to_string())));
                page.put("dock-place", &format!("place-{number}"), &props);
            }
        }
        for number in self.place.places.keys() {
            if !places.contains_key(number) {
                page.remove("dock-place", &format!("place-{number}"));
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
                draw::cover(*number, cover, &props).draw(page);
            }
        }
        (self.place.places, self.place.covers) = (places, covers);
    }

    fn draw_bar(&mut self, can_hide: bool, moved: &[Prop], page: &mut Page) {
        let mut own = Page::new(());
        draw::bar(self.place.side, self.place.is_bare, moved, &mut own);
        if can_hide {
            draw::edge(self.place.side, &mut own);
        }
        // It is only text, and always valid.
        let new = String::from_utf8_lossy(&own.commands).into_owned();
        if new == self.place.sent {
            return;
        }
        if self.place.sent.contains("+view edge") && !can_hide {
            page.remove("view", "edge");
        }
        page.commands.extend(new.bytes());
        self.place.sent = new;
    }

    /// Where the first thing in the dock is along it, which is the button for all apps
    pub fn first_place(&mut self) -> f64 {
        let (items, minis) = (self.items(), self.minis());
        let slots = self.slots(&items, &minis);
        let (side, size) = (self.place.side, (self.width, self.height));
        let all = pictures(&slots, side, size, self.place.padding());
        let first = all.first().map_or([0.0; 4], |(_, area)| *area);
        let start = if side.is_bottom() { first[0] } else { first[1] };
        start + ICON / 2.0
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
        let all = pictures(&slots, Side::Bottom, screen, 6.0);
        // 52 + 52 + 9 + 76, and 4 between them, in the middle
        assert_eq!(all[0].1, [404.0, 730.0, 44.0, 44.0]);
        assert_eq!(all[1].1, [460.0, 730.0, 44.0, 44.0]);
        assert_eq!(all[3], (Slot::Mini(4), [529.0, 730.0, 68.0, 44.0]));
        // From the top to the bottom, and as far from the edge
        let all = pictures(&slots, Side::Left, screen, 6.0);
        assert_eq!(all[1].1[0], 18.0);
        assert_eq!(all[1].1[1] - all[0].1[1], 64.0);
        let all = pictures(&slots, Side::Right, screen, 6.0);
        assert_eq!(all[0].1[0] + 44.0, 1000.0 - 18.0);
        // A theme without any space around them
        let all = pictures(&slots, Side::Bottom, screen, 0.0);
        assert_eq!(all[0].1, [404.0, 736.0, 44.0, 44.0]);
    }
}

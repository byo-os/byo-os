//! Menus on a phone. There is no space for a submenu next to its menu, so it takes the place of it, and a row at
//! its top goes back. A finger that has opened a menu can go on to an item of it without being lifted. The menus of an
//! app are in a row that comes down from the top of the screen, and slides with the finger if it is wider than that. See “On phones” in `POPUPS.md`.

use std::time::{Duration, Instant};

use byo::Prop;
use byo::screens::is_phone;
use byo_kit::localized::is_mirrored;
use byo_kit::motion;
use byo_kit::out::val;
use byo_kit::page::Page;
use byo_kit::props::get;
use byo_kit::tr;

use crate::place::{self, EDGE, GAP, Point, Rect};
use crate::{Object, PATIENCE, Popup, Popups, draw, has_more, is_usable, text};

/// A finger moves this far without anyone wanting that.
pub const STILL: f64 = 10.0;

/// How far a finger covers what is around it
const COVERED: f64 = 12.0;

/// How high a menu can always be, however little space there is next to what has opened it
const LEAST: f64 = 240.0;

/// The bar at the bottom, which is always there
const HOME: f64 = 20.0;

/// Stands for the row that goes back, where others have the index of an item
pub const BACK: usize = usize::MAX;

/// Someone who rests on an item moves less than this.
const RESTS: f64 = 5.0;

/// If nobody has moved a finger by then, the titles come down by themselves.
const UNMOVED: Duration = Duration::from_millis(150);

/// Titles that were pulled down less than this part of their way go back up.
const ENOUGH: f64 = 0.5;
/// How far a finger has at least to go for all of it
const WAY: f64 = 32.0;

/// How far from the ends of the row of titles a finger already sees its first and last one
const SIDE: f64 = 16.0;
/// How much one sees of what is next to a title that is open
const PEEK: f64 = 32.0;
/// How fast the row gets to where it belongs. After three times as long, it is there.
const EASES: Duration = Duration::from_millis(40);

/// How close to an end of a menu a finger has to be to see more of it, how far it goes then, and how often
const END: f64 = 40.0;
const STEP: f64 = 5.0;
const OFTEN: Duration = Duration::from_millis(16);

/// The titles of a menu bar that someone pulls down from the top of the screen
#[derive(Debug, Clone, Copy)]
pub struct Pulled {
    /// Where they are once they are there
    pub top: f64,
    /// Where the finger was at first
    from: f64,
    /// How much of the way they are down
    pub share: f64,
    /// They are there, whatever the finger does.
    pub is_out: bool,
    /// When they come by themselves
    until: Option<Instant>,
}

impl Pulled {
    /// Those of a popup, if it has any
    pub fn new(popup: &Object, now: Instant) -> Option<Self> {
        let side = |name| text(popup, name).parse::<f64>().ok();
        popup.props.contains_key("titles").then(|| {
            let top = side("y").unwrap_or(0.0);
            Self {
                top,
                from: side("from-y").unwrap_or(top),
                share: 0.0,
                is_out: false,
                until: Some(now + UNMOVED),
            }
        })
    }

    /// The finger is there.
    fn follow(&mut self, y: f64) {
        let way = (self.top - self.from).max(WAY);
        self.share = ((y - self.from) / way).clamp(0.0, 1.0);
        self.is_out = self.share >= 1.0;
    }
}

/// How far the row of titles is scrolled, as it can be wider than the screen
#[derive(Debug, Default)]
pub struct Row {
    /// Of each title, once that is known
    widths: Vec<f64>,
    /// Of all that is in it
    content: f64,
    /// How far it is from its start
    at: f64,
    /// Where it goes, and when it has moved last
    goal: Option<(f64, Instant)>,
}

/// Where titles are in a row that is wider than the screen
struct Titles {
    width: f64,
    content: f64,
    /// Where each begins, and where the last one ends
    edges: Vec<f64>,
}

impl Titles {
    /// How far the row has to be scrolled for a finger at `x`. All of it goes by while that moves from one side of the
    /// screen to the other.
    fn goal(&self, x: f64) -> f64 {
        let share = (x - EDGE - SIDE) / (self.width - 2.0 * SIDE).max(1.0);
        share.clamp(0.0, 1.0) * self.most()
    }

    fn most(&self) -> f64 {
        self.content - self.width
    }

    /// The title at a place in the row, or the one that is closest
    fn title_at(&self, x: f64) -> usize {
        let last = self.edges.len() - 1;
        self.edges[1..last].partition_point(|edge| *edge <= x)
    }
}

/// A menu that is longer than it can be is scrolled by a finger at one of its ends.
#[derive(Debug, Clone, Copy)]
pub struct Scroll {
    level: usize,
    by: f64,
    next: Instant,
}

fn distance(a: Point, b: Point) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// What a menu is next to. Only those that a finger opens anywhere have no size there, and that is on top of the first
/// item.
fn covered(anchor: Rect) -> Rect {
    match anchor.h > 0.0 {
        true => anchor,
        false => Rect {
            y: anchor.y - COVERED,
            h: 2.0 * COVERED,
            ..anchor
        },
    }
}

/// Next to `anchor`, on the side with more space if it doesn't fit below
pub fn spot(anchor: Rect, size: (f64, f64), screen: Rect) -> Point {
    crate::placed(place::below, covered(anchor), size, screen)
}

/// How high a menu can be next to `anchor`. The rest of it can be scrolled.
pub fn most(anchor: Rect, screen: Rect) -> f64 {
    let anchor = covered(anchor);
    let below = screen.y + screen.h - EDGE - anchor.y - anchor.h - GAP;
    let above = anchor.y - GAP - EDGE - screen.y;
    let most = below.max(above).max(LEAST);
    most.min(screen.h - 2.0 * EDGE)
}

pub fn back_id(popup: u32, level: usize) -> String {
    format!("p{popup}-l{level}-back")
}

/// The row that goes back to the menu that a submenu is from
pub fn draw_back(
    page: &mut Page,
    popup: u32,
    level: usize,
    menu: Option<&Object>,
    is_current: bool,
    is_plain: bool,
) {
    let id = back_id(popup, level);
    let look = |name: &str| {
        if is_current {
            name.to_owned()
        } else {
            String::new()
        }
    };
    let plain = if is_plain { "skin-menu-item-plain" } else { "" };
    let class = format!(
        "flex-row items-center h-item px-item gap-group shrink-0 skin-menu-item {}",
        look(&format!("skin-menu-item-active {plain}"))
    );
    let props = [
        val("class", class),
        val("events", draw::FINGER_EVENTS),
        val("aria-label", tr!("Back")),
    ];
    page.put_with("view", &id, &props, |page| {
        let props = [
            val("name", "sf:chevron.left fd:go-previous"),
            val("size", "16"),
            val("class", "w-4 h-4 shrink-0"),
        ];
        page.put("icon", &format!("{id}-i"), &props);
        let label = menu.map_or("", |m| text(m, "label"));
        let class = format!(
            "text-sm font-semibold truncate skin-menu-item-label {}",
            look("skin-menu-item-label-active")
        );
        page.text(&format!("{id}-t"), label, &class);
    });
    page.view(
        &format!("{id}-line"),
        "shrink-0 skin-menu-separator",
        |_| (),
    );
}

/// The row of titles. If it is wider than the screen, it is cut off at its ends, and can be scrolled.
pub fn draw_titles(popups: &Popups, open: &Popup, bar: Pulled, page: &mut Page) {
    let Some(level) = open.levels.first() else {
        return;
    };
    let id = format!("p{}-l0", open.number);
    popups.use_second();
    let is_plain = popups.is_plain();
    let plain = if is_plain { "skin-menu-plain" } else { "" };
    let height = level.size.map_or(100.0, |s| s.1);
    let (left, width) = popups.sides(open);
    // It comes from below the status bar.
    let up = (bar.share - 1.0) * (height + GAP);
    let moves = match bar.is_out {
        true => format!(
            "translate-y {}, opacity 150ms ease-out",
            motion::FIRM.name()
        ),
        false => "none".to_owned(),
    };
    let class = format!(
        "absolute dir-auto pointer-events-auto left-[{:.0}px] top-[{:.0}px] w-[{:.0}px] flex-row items-center \
         overflow-x-scroll skin-menu {plain}",
        left + EDGE,
        bar.top,
        width - 2.0 * EDGE
    );
    let mut props = vec![
        val("class", class),
        val("events", format!("{}, scroll", draw::LEVEL_EVENTS)),
        val(
            "translate-y",
            format!("{:.1}", if up == 0.0 { 0.0 } else { up }),
        ),
        val("opacity", format!("{:.2}", bar.share)),
        val("transition", moves),
    ];
    props.push(open.whose());
    props.extend(popups.device_of(open));
    page.put_with("view", &id, &props, |page| {
        for (i, item) in popups.items(level).into_iter().enumerate() {
            let id = draw::item_id(open.number, 0, i);
            let look = |name: &str| match level.current == Some(i) {
                true => name.to_owned(),
                false => String::new(),
            };
            let active = match is_plain {
                true => look("skin-menu-item-active skin-menu-item-plain"),
                false => look("skin-menu-item-active"),
            };
            let class =
                format!("flex-row items-center shrink-0 h-item px-3 skin-menu-item {active}");
            let events = format!("{}, resize", draw::FINGER_EVENTS);
            let props = [val("class", class), val("events", events)];
            page.put_with("view", &id, &props, |page| {
                let weight = match item.props.contains_key("strong") {
                    true => "font-bold",
                    false => "",
                };
                let class = format!(
                    "text-sm whitespace-nowrap {weight} skin-menu-item-label {}",
                    look("skin-menu-item-label-active")
                );
                page.text(&format!("{id}-t"), text(item, "label"), &class);
            });
        }
    });
}

impl Popup {
    /// The first of its menus that takes the place of others. Titles stay above them.
    pub fn base(&self) -> usize {
        usize::from(self.titles.is_some())
    }

    fn is_title(&self, level: usize) -> bool {
        self.titles.is_some() && level == 0
    }

    /// When something happens by itself
    pub fn due(&self) -> Option<Instant> {
        let next = self.next.map(|(at, ..)| at);
        let titles = self.titles.and_then(|t| t.until);
        let scrolls = self.scrolls.map(|s| s.next);
        let slides = self.row.goal.map(|(_, since)| since + OFTEN);
        [next, titles, scrolls, slides].into_iter().flatten().min()
    }

    fn here(&self) -> Option<Point> {
        self.trail.back().map(|(_, at)| *at)
    }

    /// Whether the finger isn't on the button any more that the menu is next to, if it is next to one
    fn is_away(&self) -> bool {
        let anchor = self.levels.first().and_then(|l| l.anchor);
        let anchor = anchor.filter(|a| a.h > 0.0 && self.titles.is_none());
        anchor.zip(self.here()).is_some_and(|(a, (x, y))| {
            let around = Rect {
                x: a.x - STILL,
                y: a.y - STILL,
                w: a.w + 2.0 * STILL,
                h: a.h + 2.0 * STILL,
            };
            !around.has((x, y))
        })
    }

    /// Something else is below the finger now, although it hasn't moved. It has to, before that counts.
    fn rest_here(&mut self, now: Instant) {
        self.pressed = None;
        self.rested = self.here();
        self.first = self.rested.map(|at| (now, at));
        if let Some(last) = self.levels.last_mut() {
            last.current = None;
        }
    }

    fn go_back(&mut self) {
        if self.levels.len() > self.base() + 1 {
            self.levels.pop();
        }
        if let Some(last) = self.levels.last_mut() {
            last.current = None;
        }
    }
}

impl Popups {
    /// Whether a popup is on a phone. Until it is known where it is, that is what it says itself, or what the main screen is.
    pub fn is_phone(&self, popup: &Popup) -> bool {
        if let Some(screen) = self.screen_for(popup) {
            return screen.is_phone();
        }
        let said = self.tree.get(&popup.id).map_or("", |p| text(p, "device"));
        let all = self.tree.objects_of_type("appearance");
        match said {
            "" => all.iter().any(|a| is_phone(text(a, "device"))),
            said => is_phone(said),
        }
    }

    /// What a menu says about that if there are several kinds of devices, as all of them are drawn in one place
    pub fn device_of(&self, popup: &Popup) -> Option<Prop> {
        let phones = self.known.iter().filter(|s| s.is_phone()).count();
        let are_mixed = phones > 0 && phones < self.known.len();
        let is_phone = are_mixed.then(|| self.is_phone(popup))?;
        Some(val("device", if is_phone { "phone" } else { "desktop" }))
    }

    /// Where the screen of a popup begins, and how wide it is
    fn sides(&self, popup: &Popup) -> (f64, f64) {
        let screen = self.screen_for(popup).map(|s| s.place);
        screen.map_or((0.0, self.screen.0), |p| (p.x, p.width))
    }

    /// Whether only its last menu is seen. Those that stay are for desktops.
    pub fn is_stacked(&self, popup: &Popup) -> bool {
        !popup.stays && (popup.titles.is_some() || self.is_phone(popup))
    }

    /// The part of the screen that nothing covers: the status bar, the bar at the bottom, or the keyboard
    pub fn free(&self, screen: Rect) -> Rect {
        let own = self.known.at(screen.x, screen.y);
        let is_here = |r: &&Object| match (text(r, "screen"), own) {
            _ if self.known.len() < 2 => true,
            ("", own) => own.is_some_and(|s| s.is_main),
            (id, own) => own.is_some_and(|s| s.id == id),
        };
        let mut all = self.tree.objects_of_type("reserve");
        all.retain(is_here);
        let most = |side: &str| {
            let sides = all.iter().filter_map(|r| text(r, side).parse::<f64>().ok());
            sides.filter(|s| s.is_finite()).fold(0.0, f64::max)
        };
        let (top, bottom) = (most("top"), most("bottom").max(HOME));
        Rect {
            y: screen.y + top,
            h: (screen.h - top - bottom).max(0.0),
            ..screen
        }
    }

    /// What a menu is next to, and the space for it. All that take the place of each other have the same.
    fn around(&self, popup: &Popup) -> Option<(Rect, Rect)> {
        let anchor = popup.levels.get(popup.base())?.anchor;
        let anchor = match popup.titles {
            Some(titles) => {
                let slides = self.titles_of(popup).and_then(|row| {
                    let open = popup.levels.first()?.current?;
                    let (start, end) = (*row.edges.get(open)?, *row.edges.get(open + 1)?);
                    Some((EDGE + start - popup.row.at, end - start))
                });
                let (left, width) = self.sides(popup);
                let slides = slides.map(|(x, w)| match is_mirrored() {
                    true => (left + width - x - w, w),
                    false => (left + x, w),
                });
                let (x, w) = slides.or(anchor.map(|a| (a.x, a.w)))?;
                // Below the whole row, not only that title
                Rect {
                    x,
                    y: titles.top,
                    w,
                    h: popup.levels.first()?.size?.1,
                }
            }
            None => anchor?,
        };
        let screen = self.free(self.screen_of(anchor));
        Some((anchor, screen))
    }

    /// Where one of its menus is on a phone, once that is known
    pub fn spot_of(&self, popup: &Popup, level: usize) -> Option<Point> {
        if let Some(titles) = popup.titles.filter(|_| level == 0) {
            return Some((self.sides(popup).0 + EDGE, titles.top));
        }
        let (anchor, screen) = self.around(popup)?;
        Some(spot(anchor, popup.levels.get(level)?.size?, screen))
    }

    /// How high its menus can be
    pub fn most_of(&self, popup: &Popup) -> f64 {
        match self.around(popup) {
            Some((anchor, screen)) => most(anchor, screen),
            // Until it is known what it is next to
            None => {
                let first = popup.levels.first().and_then(|l| l.anchor);
                self.free(self.screen_of(first.unwrap_or_default())).h - 2.0 * EDGE
            }
        }
    }

    /// A finger, or the mouse in the place of one, does something. `index` is one of an item, or `BACK`. Returns `false`
    /// if that is the same as on a desktop.
    pub fn phone_event(
        &mut self,
        number: u32,
        (level, index): (Option<usize>, Option<usize>),
        kind: &str,
        props: &[Prop],
        now: Instant,
    ) -> bool {
        let is_other = get(props, "button").is_some_and(|b| b != "0");
        if is_other && matches!(kind, "pointerdown" | "pointerup") {
            // Holding an item is nothing special.
            return level.is_some() || kind == "pointerup";
        }
        let Some(popup) = self.popup(number) else {
            return false;
        };
        match (kind, level, index) {
            ("resize", Some(level), index) if popup.is_title(level) => {
                let side = |name| byo_kit::props::number(props, name).unwrap_or(0.0);
                let Some(index) = index else {
                    popup.row.content = side("content-width");
                    return false;
                };
                if popup.row.widths.len() <= index {
                    popup.row.widths.resize(index + 1, 0.0);
                }
                popup.row.widths[index] = side("width");
            }
            // What we have scrolled ourselves has no delta.
            ("scroll", ..) => {
                let at = byo_kit::props::number(props, "scroll-x");
                if let Some(at) = at.filter(|_| byo_kit::props::has(props, "delta-x")) {
                    (popup.row.at, popup.row.goal) = (at, None);
                }
            }
            ("pointermove", ..) => self.sweep(number, (level, index), props, now),
            ("pointerenter", Some(level), Some(index)) => {
                let _ = self.follow(number, props, now);
                let Some(popup) = self.popup(number) else {
                    return true;
                };
                if !popup.is_title(level) && popup.rested.is_none() {
                    self.mark(number, level, index);
                }
            }
            ("pointerleave", Some(level), Some(_)) => {
                popup.next = None;
                // What leads to a menu that one sees stays marked.
                if popup.levels.len() == level + 1 {
                    popup.levels[level].current = None;
                }
            }
            ("pointerdown", Some(level), Some(index)) => {
                popup.pressed = Some((level, index));
                popup.rested = None;
                if popup.is_title(level) {
                    self.open_title(number, index, now);
                }
            }
            ("pointerup", ..) => self.lift(number, (level, index), props, now),
            ("click", _, Some(BACK)) => popup.go_back(),
            (_, _, Some(BACK)) => {}
            _ => return false,
        }
        true
    }

    /// Have an item look like the one that would be chosen.
    fn mark(&mut self, number: u32, level: usize, index: usize) {
        if index != BACK {
            return self.select(number, level, index, false);
        }
        let Some(popup) = self.popup(number) else {
            return;
        };
        popup.next = None;
        if let Some(level) = popup.levels.get_mut(level) {
            level.current = Some(BACK);
        }
    }

    /// It has moved.
    fn sweep(
        &mut self,
        number: u32,
        (level, index): (Option<usize>, Option<usize>),
        props: &[Prop],
        now: Instant,
    ) {
        let Some(point) = self.follow(number, props, now) else {
            return;
        };
        let is_down = byo_kit::props::number(props, "buttons").is_some_and(|b| b > 0.0);
        if !is_down {
            // The mouse has none pressed, or it was released before we were there.
            return self.let_out(number);
        }
        let Some(popup) = self.popup(number) else {
            return;
        };
        popup.scrolls = popup.scrolls.filter(|s| Some(s.level) == level);
        let mut is_out = true;
        // Once they are there, they stay.
        if let Some(titles) = popup.titles.as_mut().filter(|t| !t.is_out) {
            let first = popup.first.map_or(point, |(_, at)| at);
            if titles.until.is_some() && distance(first, point) <= STILL {
                return;
            }
            titles.until = None;
            titles.follow(point.1);
            is_out = titles.is_out;
        }
        let title = self.slide(number, point, now);
        let Some(popup) = self.popup(number).filter(|_| is_out) else {
            return;
        };
        if popup.rested.is_some_and(|at| distance(at, point) <= STILL) {
            return;
        }
        popup.rested = None;
        if let Some(title) = title {
            popup.next = None;
            return self.select(number, 0, title, true);
        }
        let (Some(level), Some(index)) = (level, index) else {
            popup.next = None;
            if let Some(level) = level {
                self.scroll_at_ends(number, level, point, now);
            }
            return;
        };
        if popup.is_title(level) {
            return self.select(number, level, index, true);
        }
        let is_current = popup.levels.get(level).and_then(|l| l.current) == Some(index);
        if !is_current {
            self.mark(number, level, index);
        }
        self.scroll_at_ends(number, level, point, now);
        let Some(popup) = self.popups.iter().find(|p| p.number == number) else {
            return;
        };
        let opens = match index {
            BACK => popup.pressed != Some((level, BACK)),
            index => popup.levels.get(level).is_some_and(|l| {
                let items = self.items(l);
                items
                    .get(index)
                    .is_some_and(|i| is_usable(i) && has_more(i))
            }),
        };
        if let Some(popup) = self.popup(number).filter(|_| opens) {
            let has_moved = |at| distance(at, point) > RESTS;
            if popup.next.is_none() || popup.rests.is_none_or(has_moved) {
                popup.next = Some((now + PATIENCE, level, index));
                popup.rests = Some(point);
            }
        }
    }

    /// Where the titles are, if there isn't enough space for all of them
    fn titles_of(&self, popup: &Popup) -> Option<Titles> {
        popup.titles?;
        let level = popup.levels.first()?;
        let (width, content) = (level.size?.0, popup.row.content);
        let widths = popup.row.widths.get(..self.items(level).len())?;
        if widths.is_empty() || widths.contains(&0.0) || content <= width + 1.0 {
            return None;
        }
        // What is left is the space at both ends.
        let mut edge = ((content - widths.iter().sum::<f64>()) / 2.0).max(0.0);
        let mut edges = vec![edge];
        for width in widths {
            edge += width;
            edges.push(edge);
        }
        Some(Titles {
            width,
            content,
            edges,
        })
    }

    /// A finger that has come from somewhere else is at the height of the titles, or above them. If there isn't enough space for
    /// all, they slide to where it is. Returns the one that it is on then, even if the row isn't there yet. One that was pressed
    /// here only scrolls them, as anywhere else.
    fn slide(&mut self, number: u32, (x, y): Point, now: Instant) -> Option<usize> {
        let popup = self.popups.iter().find(|p| p.number == number)?;
        let top = popup.titles?.top;
        let bottom = top + popup.levels.first()?.size?.1;
        if popup.pressed.is_some() || y > bottom {
            return None;
        }
        let row = self.titles_of(popup)?;
        let (left, width) = self.sides(popup);
        let x = match is_mirrored() {
            true => left + width - x,
            false => x - left,
        };
        let goal = row.goal(x);
        let title = row.title_at(goal + x - EDGE);
        self.glide(number, goal, now);
        (y >= top).then_some(title)
    }

    /// Have the row of titles go somewhere.
    fn glide(&mut self, number: u32, goal: f64, now: Instant) {
        let Some(popup) = self.popup(number) else {
            return;
        };
        let since = popup.row.goal.map_or(now, |(_, since)| since);
        let is_there = (popup.row.at - goal).abs() < 0.5;
        popup.row.goal = (!is_there).then_some((goal, since));
    }

    /// Open the menu of a title, and have all of the title in sight.
    fn open_title(&mut self, number: u32, index: usize, now: Instant) {
        self.select(number, 0, index, true);
        let Some(popup) = self.popups.iter().find(|p| p.number == number) else {
            return;
        };
        let Some(row) = self.titles_of(popup) else {
            return;
        };
        let (Some(start), Some(end)) = (row.edges.get(index), row.edges.get(index + 1)) else {
            return;
        };
        let at = popup.row.at;
        let least = end + PEEK - row.width;
        let goal = at.max(least).min(start - PEEK).clamp(0.0, row.most());
        self.glide(number, goal, now);
    }

    /// See more of a menu that doesn't fit.
    fn scroll_at_ends(&mut self, number: u32, level: usize, (_, y): Point, now: Instant) {
        let Some(popup) = self.popups.iter().find(|p| p.number == number) else {
            return;
        };
        let top = self.spot_of(popup, level).map(|s| s.1);
        let size = popup
            .levels
            .get(level)
            .and_then(|l| Some((l.size?.1, l.content)));
        let by = match (top, size) {
            (Some(top), Some((height, content))) if content > height + 1.0 => {
                if y < top + END {
                    -STEP
                } else if y > top + height - END {
                    STEP
                } else {
                    0.0
                }
            }
            _ => 0.0,
        };
        let Some(popup) = self.popup(number) else {
            return;
        };
        popup.scrolls = match popup.scrolls {
            _ if by == 0.0 => None,
            Some(old) if old.by == by => Some(old),
            _ => Some(Scroll {
                level,
                by,
                next: now + OFTEN,
            }),
        };
    }

    /// The titles are there. None of their menus is open before someone has been on one.
    fn let_out(&mut self, number: u32) {
        if let Some(titles) = self.popup(number).and_then(|p| p.titles.as_mut()) {
            (titles.is_out, titles.share, titles.until) = (true, 1.0, None);
        }
    }

    /// The finger is gone. What it was on is chosen, unless it was only pressed there. If it wasn't on anything, the
    /// menu stays, so that one can press something then.
    fn lift(
        &mut self,
        number: u32,
        (level, index): (Option<usize>, Option<usize>),
        props: &[Prop],
        now: Instant,
    ) {
        let has_moved = self.is_held(number, props, now).is_some();
        let Some(popup) = self.popup(number) else {
            return;
        };
        // One that was fast may not have moved here any more, but isn't on what has opened the menu, either.
        let has_moved = has_moved || popup.rested.is_none() && popup.is_away();
        (popup.next, popup.scrolls, popup.rested) = (None, None, None);
        if let Some(titles) = popup.titles.filter(|t| !t.is_out) {
            return match titles.until.is_none() && titles.share < ENOUGH {
                true => self.close(number, "dismissed"),
                false => self.let_out(number),
            };
        }
        // The row may still be on its way there, so another title can be below the finger.
        let here = popup.here();
        if let Some(title) = here.and_then(|at| self.slide(number, at, now)) {
            return self.select(number, 0, title, true);
        }
        let Some(popup) = self.popup(number) else {
            return;
        };
        let pressed = popup.pressed.take();
        let is_drag = pressed.map(|at| Some(at) != level.zip(index));
        match level.zip(index).filter(|_| is_drag.unwrap_or(has_moved)) {
            Some((_, BACK)) => popup.go_back(),
            Some((level, index)) => self.choose(number, level, index),
            None => self.let_out(number),
        }
    }

    /// Something of a menu on a phone is due.
    pub fn phone_wait(&mut self, number: u32, now: Instant) {
        let Some(popup) = self.popup(number) else {
            return;
        };
        if let Some(scroll) = popup.scrolls.as_mut().filter(|s| s.next <= now) {
            scroll.next = now + OFTEN;
            let id = format!("p{number}-l{}", scroll.level);
            let by = val("dy", format!("{:.0}", scroll.by));
            self.out.batch(|em| em.message("scroll-by", &id, &[by]));
        }
        let Some(popup) = self.popup(number) else {
            return;
        };
        let row = &mut popup.row;
        if let Some((goal, since)) = row.goal.filter(|(_, since)| *since + OFTEN <= now) {
            let time = now.duration_since(since).as_secs_f64();
            row.at += (goal - row.at) * (1.0 - (-time / EASES.as_secs_f64()).exp());
            row.goal = Some((goal, now));
            if (goal - row.at).abs() < 0.5 {
                (row.at, row.goal) = (goal, None);
            }
            let id = format!("p{number}-l0");
            let to = val("x", format!("{:.1}", row.at));
            self.out.batch(|em| em.message("scroll-to", &id, &[to]));
        }
        let Some(popup) = self.popup(number) else {
            return;
        };
        let titles = popup.titles.and_then(|t| t.until);
        if titles.is_some_and(|until| until <= now) {
            return self.let_out(number);
        }
        let Some((_, level, index)) = popup.next.take_if(|(at, ..)| *at <= now) else {
            return;
        };
        match index {
            BACK => popup.go_back(),
            index => self.select(number, level, index, true),
        }
        if let Some(popup) = self.popup(number) {
            popup.rest_here(now);
        }
    }

    /// Left and right go to the menu next to it, and all that isn't deeper is closed by Escape. Returns whether it was
    /// about the titles.
    pub fn title_key(&mut self, number: u32, key: &str, now: Instant) -> bool {
        let Some(popup) = self.popups.iter().find(|p| p.number == number) else {
            return false;
        };
        if popup.titles.is_none() || popup.levels.len() > 2 {
            return false;
        }
        let count = self.items(&popup.levels[0]).len();
        let open = popup.levels[0].current;
        let at = open.unwrap_or(0);
        match key {
            "Escape" | "Tab" => self.close(number, "dismissed"),
            "ArrowRight" | "ArrowDown" | "Enter" | " " if count > 0 && open.is_none() => {
                self.open_title(number, 0, now);
            }
            "ArrowLeft" if count > 0 => self.open_title(number, (at + count - 1) % count, now),
            "ArrowRight" if count > 0 => {
                let last = popup.levels.last().filter(|_| popup.levels.len() > 1);
                let current = last.and_then(|l| Some((l, l.current?)));
                let is_deeper = current.is_some_and(|(level, i)| {
                    let items = self.items(level);
                    items.get(i).is_some_and(|item| has_more(item))
                });
                if is_deeper {
                    return false;
                }
                self.open_title(number, (at + 1) % count, now);
            }
            _ => return false,
        }
        true
    }
}

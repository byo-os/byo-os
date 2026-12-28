//! Menus on a phone. There is no space for a submenu next to its menu, so it takes the place of it, and a row at
//! its top goes back. A finger that has opened a menu can go on to an item of it without being lifted. The menus of an
//! app are in a row that comes down from the top of the screen. See “On phones” in `POPUPS.md`.

use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::motion;
use byo_kit::out::val;
use byo_kit::page::Page;
use byo_kit::props::get;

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

/// How long a finger has to be on a title that it only passes on the way down to the menu of another
const PASSES: Duration = Duration::from_millis(200);

/// If nobody has moved a finger by then, the titles come down by themselves.
const UNMOVED: Duration = Duration::from_millis(150);

/// Titles that were pulled down less than this part of their way go back up.
const ENOUGH: f64 = 0.5;
/// How far a finger has at least to go for all of it
const WAY: f64 = 32.0;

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
    place::below(covered(anchor), size, screen)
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
        val("aria-label", "Back"),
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

/// The row of titles, or several rows if there isn't enough space for all of them next to each other
pub fn draw_titles(popups: &Popups, open: &Popup, bar: Pulled, page: &mut Page) {
    let Some(level) = open.levels.first() else {
        return;
    };
    let id = format!("p{}-l0", open.number);
    let is_plain = popups.is_plain();
    let plain = if is_plain { "skin-menu-plain" } else { "" };
    let height = level.size.map_or(100.0, |s| s.1);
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
        "absolute pointer-events-auto left-[{EDGE:.0}px] top-[{:.0}px] w-[{:.0}px] flex-row flex-wrap items-center \
         skin-menu {plain}",
        bar.top,
        popups.screen.0 - 2.0 * EDGE
    );
    let props = [
        val("class", class),
        val("events", draw::LEVEL_EVENTS),
        val(
            "translate-y",
            format!("{:.1}", if up == 0.0 { 0.0 } else { up }),
        ),
        val("opacity", format!("{:.2}", bar.share)),
        val("transition", moves),
    ];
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
            let props = [val("class", class), val("events", draw::FINGER_EVENTS)];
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
        [next, titles, scrolls].into_iter().flatten().min()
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
    pub fn is_phone(&self) -> bool {
        let all = self.tree.objects_of_type("appearance");
        all.iter().any(|a| text(a, "device") == "phone")
    }

    /// Whether only its last menu is seen. Those that stay are for desktops.
    pub fn is_stacked(&self, popup: &Popup) -> bool {
        !popup.stays && (popup.titles.is_some() || self.is_phone())
    }

    /// The part of the screen that nothing covers: the status bar, the bar at the bottom, or the keyboard
    pub fn free(&self, screen: Rect) -> Rect {
        let all = self.tree.objects_of_type("reserve");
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
        let anchor = popup.levels.get(popup.base())?.anchor?;
        let screen = self.free(self.screen_of(anchor));
        let anchor = match popup.titles {
            // Below all titles, not only that one
            Some(titles) => Rect {
                y: titles.top,
                h: popup.levels.first()?.size?.1,
                ..anchor
            },
            None => anchor,
        };
        Some((anchor, screen))
    }

    /// Where one of its menus is on a phone, once that is known
    pub fn spot_of(&self, popup: &Popup, level: usize) -> Option<Point> {
        if let Some(titles) = popup.titles.filter(|_| level == 0) {
            return Some((EDGE, titles.top));
        }
        let (anchor, screen) = self.around(popup)?;
        Some(spot(anchor, popup.levels.get(level)?.size?, screen))
    }

    /// How high its menus can be
    pub fn most_of(&self, popup: &Popup) -> f64 {
        match self.around(popup) {
            Some((anchor, screen)) => most(anchor, screen),
            // Until it is known what it is next to
            None => self.free(self.screen_of(Rect::default())).h - 2.0 * EDGE,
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
                    self.select(number, level, index, true);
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
        let has_menu = popup.levels.len() > 1;
        if let Some(titles) = popup.titles.as_mut().filter(|t| !(t.is_out && has_menu)) {
            let first = popup.first.map_or(point, |(_, at)| at);
            if titles.until.is_some() && distance(first, point) <= STILL {
                return;
            }
            titles.until = None;
            titles.follow(point.1);
            if !titles.is_out {
                return;
            }
        }
        if popup.rested.is_some_and(|at| distance(at, point) <= STILL) {
            return;
        }
        popup.rested = None;
        let (Some(level), Some(index)) = (level, index) else {
            popup.next = None;
            if let Some(level) = level {
                self.scroll_at_ends(number, level, point, now);
            }
            return;
        };
        if popup.is_title(level) {
            return self.pass_title(number, index, now);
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

    /// The finger is on a title. If it only goes down, it may be on the way from another one to the menu of that.
    fn pass_title(&mut self, number: u32, index: usize, now: Instant) {
        let Some(popup) = self.popup(number) else {
            return;
        };
        let has_menu = popup.levels.len() > 1;
        if has_menu && popup.levels[0].current == Some(index) {
            popup.next = None;
            return;
        }
        let goes_down = match (popup.trail.front(), popup.trail.back()) {
            (Some((_, from)), Some((_, to))) => (to.1 - from.1).abs() > (to.0 - from.0).abs(),
            _ => false,
        };
        if !(has_menu && goes_down) {
            return self.select(number, 0, index, true);
        }
        if popup.next.is_none_or(|(.., i)| i != index) {
            popup.next = Some((now + PASSES, 0, index));
        }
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

    /// The titles are there, with the first menu if there is none yet.
    fn let_out(&mut self, number: u32) {
        let Some(popup) = self.popup(number) else {
            return;
        };
        let Some(titles) = popup.titles.as_mut() else {
            return;
        };
        if titles.is_out && popup.levels.len() > 1 {
            return;
        }
        (titles.is_out, titles.share, titles.until) = (true, 1.0, None);
        if popup.levels.len() == 1 {
            self.select(number, 0, 0, true);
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
        let titles = popup.titles.and_then(|t| t.until);
        if titles.is_some_and(|until| until <= now) {
            return self.let_out(number);
        }
        let Some((_, level, index)) = popup.next.take_if(|(at, ..)| *at <= now) else {
            return;
        };
        if popup.is_title(level) {
            return self.select(number, level, index, true);
        }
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
    pub fn title_key(&mut self, number: u32, key: &str) -> bool {
        let Some(popup) = self.popups.iter().find(|p| p.number == number) else {
            return false;
        };
        if popup.titles.is_none() || popup.levels.len() > 2 {
            return false;
        }
        let count = self.items(&popup.levels[0]).len();
        let at = popup.levels[0].current.unwrap_or(0);
        match key {
            "Escape" | "Tab" => self.close(number, "dismissed"),
            "ArrowLeft" if count > 0 => self.select(number, 0, (at + count - 1) % count, true),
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
                self.select(number, 0, (at + 1) % count, true);
            }
            _ => return false,
        }
        true
    }
}

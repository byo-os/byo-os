//! Shows menus for everyone: `popup` objects with `menu-item`s in them, or with a `menu` that
//! someone else may have made. See `POPUPS.md`.

mod draw;
mod native;
mod phone;
mod place;

use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use byo::pipes::Io;
use byo::protocol::Command;
use byo::tree::ObjectTree;
use byo::{Prop, byo_write};
use byo_kit::keys::KeyStyle;
use byo_kit::localized::is_mirrored;
use byo_kit::objects::{Object, is, text};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, number};

use place::{Point, Rect};

/// Someone who moves to an open submenu may pass other items on the way. If they stop on one for
/// so long, they mean that.
const PATIENCE: Duration = Duration::from_millis(300);

/// Someone who holds a button for so long, or moves so far, wants to choose something by releasing it.
const HOLD: Duration = Duration::from_millis(300);
const STILL: f64 = 5.0;

/// Where the pointer was so long ago says where it is going.
const TRAIL: Duration = Duration::from_millis(100);

fn is_separator(item: &Object) -> bool {
    text(item, "type") == "separator"
}

/// Whether what it opens is a menu that is somewhere else, which `from` names
fn is_elsewhere(item: &Object) -> bool {
    text(item, "type") == "menu"
}

fn has_more(item: &Object) -> bool {
    is(item, "submenu") || is_elsewhere(item) || !item.children.is_empty()
}

/// Whether one can choose it.
fn is_usable(item: &Object) -> bool {
    !is_separator(item) && !is(item, "disabled")
}

/// A menu, or a submenu of the one before it
#[derive(Default)]
struct Level {
    /// The object with the items
    menu: String,
    /// Another one whose own items come after those
    after: Option<String>,
    /// What the menu of the app has is in these menus, as that isn't shown itself.
    has_app_items: bool,
    /// What it is next to, once we know.
    anchor: Option<Rect>,
    /// That can't be seen, so it should be where the pointer is.
    is_lost: bool,
    size: Option<(f64, f64)>,
    /// How high all that is in it is
    content: f64,
    /// The index of the item that would be chosen
    current: Option<usize>,
}

struct Popup {
    id: String,
    /// Our own IDs can't have those of others in them.
    number: u32,
    seat: Option<String>,
    levels: Vec<Level>,
    /// Someone was here, and the owner hasn't destroyed it yet.
    is_closed: bool,
    /// The next item, and when it is its turn.
    next: Option<(Instant, usize, usize)>,
    /// Where the pointer was lately
    trail: VecDeque<(Instant, Point)>,
    /// When and where the pointer was here first
    first: Option<(Instant, Point)>,
    /// The item that a button was pressed on
    pressed: Option<(usize, usize)>,
    /// The menus next to it if it is one of a menu bar, and where their names are.
    bar: Vec<(String, Option<Rect>)>,
    /// Which of them it is
    at: Option<String>,
    /// The window that its menu is about
    window: Option<String>,
    /// It is there until someone closes it, and can be moved.
    stays: bool,
    /// It has what suits something that someone is typing, and the keys stay there. It stays, too, but can't be moved.
    is_passive: bool,
    /// Where it was moved to
    moved: Option<Point>,
    /// The menu of it that someone moves by its title
    drag: Option<Drag>,
    /// Its first menu is a row of titles, which comes down from the top of a phone.
    titles: Option<phone::Pulled>,
    row: phone::Row,
    /// Where a finger was when what is below it changed. It has to move before that counts.
    rested: Option<Point>,
    /// Where it was when it came to rest on an item
    rests: Option<Point>,
    /// A finger at the end of a long menu scrolls it.
    scrolls: Option<phone::Scroll>,
}

#[derive(Clone, Copy)]
struct Drag {
    level: usize,
    /// Where the pointer and the menu were at first
    from: Point,
    start: Point,
    /// Where the menu is now
    at: Point,
}

impl Popup {
    /// What it is for, so that whoever sees what is on the screen knows which app a menu belongs to
    fn whose(&self) -> Prop {
        let mut all = vec![self.id.as_str()];
        all.extend(self.window.as_deref());
        all.extend(self.at.as_deref());
        val("for", all.join(" "))
    }

    /// Back to how it is while nobody uses it
    fn rest(&mut self) {
        self.levels.truncate(1);
        self.levels.iter_mut().for_each(|l| l.current = None);
        (self.next, self.pressed, self.drag) = (None, None, None);
    }
}

/// What something is measured for
#[derive(Clone, Copy)]
enum Place {
    Level(usize),
    Bar(usize),
}

const OBSERVED: [&str; 9] = [
    "native-widgets",
    "screen",
    "reserve",
    "popup",
    "menu",
    "menu-item",
    "key-bindings",
    "appearance",
    "window-info",
];

struct Popups {
    out: SharedOut,
    tree: ObjectTree,
    /// The last one is in front.
    popups: Vec<Popup>,
    last: u32,
    /// How large the main screen is
    screen: (f64, f64),
    known: byo::screens::Screens,
    seqs: HashMap<String, u64>,
    /// The item that has to be scrolled into sight
    reveals: Option<String>,
    /// Which popup and level a `?measure` is for
    measures: HashMap<u64, (u32, Place)>,
    drawn: Parts,
    keys: KeyStyle,
    /// Whether someone holds Alt or Option, which shows others of the items
    has_alt: bool,
    /// Where a pointer was last
    last_point: Option<Point>,
    /// What the platform shows itself
    native: native::Menus,
}

/// Where a menu goes, in the direction in which people read
fn placed(
    place: fn(Rect, (f64, f64), Rect) -> Point,
    anchor: Rect,
    size: (f64, f64),
    screen: Rect,
) -> Point {
    match is_mirrored() {
        true => place::turned(place, anchor, size, screen),
        false => place(anchor, size, screen),
    }
}

impl Popups {
    fn new(out: SharedOut) -> Self {
        Self {
            out,
            tree: ObjectTree::new(),
            popups: Vec::new(),
            last: 0,
            screen: (0.0, 0.0),
            known: Default::default(),
            seqs: HashMap::new(),
            reveals: None,
            measures: HashMap::new(),
            drawn: Parts::default(),
            keys: KeyStyle::default(),
            has_alt: false,
            last_point: None,
            native: Default::default(),
        }
    }

    fn start(&self) {
        self.out.batch(|em| em.observe_many(&OBSERVED));
        byo_kit::formats::observe(&self.out);
        let mut page = Page::new(());
        draw::frame(&mut page);
        page.send(&self.out);
    }

    /// The accent color of the window that a menu is about, or else that of what it opens at
    fn accent_of(&self, popup: &Popup) -> Option<Prop> {
        let client = |id: &str| id.split_once(':').map(|(client, _)| client.to_owned());
        let named = popup.window.as_deref();
        let own = client(&popup.id);
        let mut windows = self.tree.objects_of_type("window-info");
        windows.retain(|w| match named {
            Some(window) => text(w, "window") == window,
            None => client(text(w, "window")) == own,
        });
        let window = windows.iter().find(|w| is(w, "active")).or(windows.first());
        if let Some(window) = window {
            let accent = Some(text(window, "accent")).filter(|a| !a.is_empty())?;
            return Some(val("accent", accent));
        }
        Some(val("accent-from", popup.at.clone()?))
    }

    /// Whether the items of a menu go from top to bottom, next to each other. Those that are as wide as a phone keep theirs.
    fn is_turned(&self, popup: &Popup) -> bool {
        let all = self.tree.objects_of_type("appearance");
        all.iter().any(|a| text(a, "direction") == "vertical") && !self.is_stacked(popup)
    }

    /// Whether the next one is at the left then
    fn is_from_right(&self) -> bool {
        let all = self.tree.objects_of_type("appearance");
        all.iter().any(|a| text(a, "writing") == "vertical-rl")
    }

    /// Where a menu goes whose items are next to each other
    fn placed_turned(
        &self,
        place: fn(Rect, (f64, f64), Rect) -> Point,
        anchor: Rect,
        size: (f64, f64),
        screen: Rect,
    ) -> Point {
        match self.is_from_right() {
            true => place::turned(place, anchor, size, screen),
            false => place(anchor, size, screen),
        }
    }

    /// Whether what opens below a `select` is a list, instead of a menu
    fn has_lists(&self) -> bool {
        let all = self.tree.objects_of_type("appearance");
        all.iter().any(|a| text(a, "select-look") == "list")
    }

    /// Whether the theme has menus that nothing can be seen through
    fn is_plain(&self) -> bool {
        let all = self.tree.objects_of_type("appearance");
        all.iter().any(|a| text(a, "menu-look") == "plain")
    }

    /// Whether menus have space for check marks even if there are none
    fn has_marks(&self) -> bool {
        let all = self.tree.objects_of_type("appearance");
        all.iter().any(|a| text(a, "menu-signs") == "always")
    }

    fn seq(&mut self, kind: &str) -> u64 {
        let next = self.seqs.entry(kind.to_owned()).or_default();
        *next += 1;
        *next - 1
    }

    /// The items of a level. Lines that nothing is between are one, as apps hide what is there.
    fn items(&self, level: &Level) -> Vec<&Object> {
        self.items_of(&level.menu, level.after.as_ref(), level.has_app_items)
    }

    fn items_of(&self, menu: &String, after: Option<&String>, has_app_items: bool) -> Vec<&Object> {
        let menus = [Some(menu), after].into_iter().flatten();
        let menus = menus.filter_map(|id| self.tree.get(id));
        let items = menus.flat_map(|m| match has_app_items {
            true => byo_kit::bar::items(&self.tree, m),
            false => byo_kit::bar::items_beside_app(&self.tree, m),
        });
        let items = items.filter_map(|item| match text(item, "type") {
            // Whoever has made it may have removed it since.
            "item" => {
                let from = byo_kit::bar::whole(text(item, "from"), item);
                let found = self.tree.get(&from)?;
                let is_real = found.kind.as_type() == Some("menu-item")
                    && !matches!(text(found, "type"), "item" | "items");
                is_real.then_some(found)
            }
            _ => Some(item),
        });
        let mut shown: Vec<&Object> = Vec::new();
        for item in items {
            let is_line = |o: &Object| text(o, "type") == "separator";
            match (is(item, "alternate"), self.has_alt) {
                (true, false) => continue,
                // It takes the place of the one before it.
                (true, true) if text(item, "alternate") != "more" => drop(shown.pop()),
                _ => {}
            }
            if !is_line(item) || shown.last().is_some_and(|last| !is_line(last)) {
                shown.push(item);
            }
        }
        shown.pop_if(|last| text(last, "type") == "separator");
        shown
    }

    fn tell(&mut self, kind: &str, target: &str, seat: Option<String>, props: &[Prop]) {
        let seq = self.seq(kind);
        let mut props = props.to_vec();
        props.extend(seat.map(|s| val("seat", s)));
        self.out.batch(|em| em.event(kind, seq, target, &props));
    }

    fn measure(&mut self, target: &str, popup: u32, place: Place) {
        let seq = self.seq("?measure");
        self.measures.insert(seq, (popup, place));
        self.out.batch(|em| em.request("measure", seq, target, &[]));
    }

    fn popup(&mut self, number: u32) -> Option<&mut Popup> {
        self.popups.iter_mut().find(|p| p.number == number)
    }

    /// The screen of a popup, if there are several: the one that it says, or else that of what it is next to
    fn screen_for(&self, popup: &Popup) -> Option<&byo::screens::Screen> {
        if self.known.len() < 2 {
            return None;
        }
        let said = self.tree.get(&popup.id).map_or("", |p| text(p, "screen"));
        self.known.get(said).or_else(|| {
            let Rect { x, y, w, h } = popup.levels.first()?.anchor?;
            self.known.around(&byo::screens::Place::new(x, y, w, h))
        })
    }

    /// The screen that something is on
    fn screen_of(&self, anchor: Rect) -> Rect {
        let (w, h) = self.screen;
        let main = Rect {
            x: 0.0,
            y: 0.0,
            w,
            h,
        };
        if self.known.len() < 2 {
            return main;
        }
        let Rect { x, y, w, h } = anchor;
        let screen = self.known.around(&byo::screens::Place::new(x, y, w, h));
        screen.map_or(main, |s| Rect {
            x: s.place.x,
            y: s.place.y,
            w: s.place.width,
            h: s.place.height,
        })
    }

    /// Where all of them are, if there are several
    fn all_screens(&self) -> Option<Rect> {
        let mut places = self.known.iter().map(|s| s.place);
        let first = places.next().filter(|_| self.known.len() > 1)?;
        let (mut x, mut y, mut right, mut bottom) =
            (first.x, first.y, first.right(), first.bottom());
        for place in places {
            (x, y) = (x.min(place.x), y.min(place.y));
            (right, bottom) = (right.max(place.right()), bottom.max(place.bottom()));
        }
        Some(Rect {
            x,
            y,
            w: right - x,
            h: bottom - y,
        })
    }

    fn open(&mut self, id: &String, now: Instant) {
        let Some(object) = self.tree.get(id) else {
            return;
        };
        let of = |name| Some(text(object, name)).filter(|v| !v.is_empty());
        let side = |name| of(name).and_then(|v| v.parse::<f64>().ok());
        let at = of("at").map(str::to_owned);
        let anchor = at.is_none().then(|| Rect {
            x: side("x").unwrap_or(0.0),
            y: side("y").unwrap_or(0.0),
            ..Rect::default()
        });
        // Their own objects, the owner doesn't have to say whose they are.
        let whole = |name: &str| match (name.contains(':'), id.split_once(':')) {
            (false, Some((client, _))) => format!("{client}:{name}"),
            _ => name.to_owned(),
        };
        let at = at.map(|at| whole(&at));
        let menu = of("menu").map_or(id.clone(), whole);
        let after = (menu != *id).then(|| id.clone());
        let bar = text(object, "bar").split_whitespace();
        let bar: Vec<_> = bar.map(|b| (whole(b), None)).collect();
        let window = of("window").map(whole);
        let is_passive = is(object, "passive");
        let stays = is(object, "stays") || is_passive;
        let has_app_items = is(object, "app-items");
        let titles = phone::Pulled::new(object, now);
        let seat = of("seat").map(str::to_owned);
        self.popups.retain(|p| p.id != *id);
        if self.popups.is_empty() {
            // Nobody has told us since.
            self.has_alt = false;
        }
        self.last += 1;
        let number = self.last;
        self.popups.push(Popup {
            id: id.clone(),
            number,
            seat: seat.clone(),
            levels: vec![Level {
                menu: menu.clone(),
                after,
                has_app_items,
                anchor,
                ..Level::default()
            }],
            is_closed: false,
            next: None,
            trail: VecDeque::new(),
            first: None,
            pressed: None,
            bar: bar.clone(),
            at: at.clone(),
            window,
            stays,
            is_passive,
            moved: None,
            drag: None,
            titles,
            row: phone::Row::default(),
            rested: None,
            rests: None,
            scrolls: None,
        });
        if let Some(at) = at {
            self.measure(&at, number, Place::Level(0));
        }
        // The title in a menu bar is an item, and may only be filled now.
        if let Some(menu) = self.tree.get(&menu)
            && menu.kind.as_type() == Some("menu-item")
        {
            self.tell("open-menu", &menu.id.clone(), seat.clone(), &[]);
        }
        for (i, (name, _)) in bar.iter().enumerate() {
            self.measure(name, number, Place::Bar(i));
        }
    }

    /// Nothing is where it was any more.
    fn close_all(&mut self) {
        for popup in self.popups.iter_mut().filter(|p| p.stays) {
            popup.rest();
        }
        let open = self.popups.iter().filter(|p| !p.stays || p.is_passive);
        let open: Vec<u32> = open.map(|p| p.number).collect();
        open.into_iter().for_each(|n| self.close(n, "dismissed"));
    }

    /// Something was chosen, or pressed next to it. A menu that stays only loses its submenus.
    fn finish(&mut self, number: u32, reason: &str) {
        match self.popup(number) {
            Some(popup) if popup.stays => popup.rest(),
            _ => self.close(number, reason),
        }
    }

    /// Someone moves a menu that stays, or tears a submenu off it.
    fn title_event(&mut self, number: u32, level: usize, kind: &str, props: &[Prop]) {
        let to = (number_of(props, "client-x"), number_of(props, "client-y"));
        let start = self.place_of(number, level);
        let Some(popup) = self.popup(number).filter(|p| p.stays) else {
            return;
        };
        match kind {
            "pointerdown" if get(props, "button").unwrap_or("0") == "0" => {
                let Some(start) = start else {
                    return;
                };
                popup.levels.truncate(level + 1);
                popup.next = None;
                popup.drag = Some(Drag {
                    level,
                    from: to,
                    start,
                    at: start,
                });
                let title = draw::title_id(number, level);
                self.out.batch(|em| em.message("capture", &title, &[]));
            }
            "pointermove" => {
                if let Some(drag) = &mut popup.drag {
                    let (x, y) = (to.0 - drag.from.0, to.1 - drag.from.1);
                    drag.at = (drag.start.0 + x, drag.start.1 + y);
                }
            }
            "pointerup" => {
                let Some(Drag { at, start, .. }) = popup.drag.take() else {
                    return;
                };
                if (at.0 - start.0).hypot(at.1 - start.1) <= STILL {
                    return;
                }
                let menu = popup.levels.get(level).map(|l| l.menu.clone());
                match level {
                    0 => popup.moved = Some(at),
                    // The owner makes one of its own of it.
                    _ => {
                        popup.levels.truncate(level);
                        popup.levels.iter_mut().for_each(|l| l.current = None);
                    }
                }
                let (id, seat) = (popup.id.clone(), popup.seat.clone());
                let props = [
                    val("menu", menu.unwrap_or_default()),
                    val("x", format!("{:.0}", at.0)),
                    val("y", format!("{:.0}", at.1)),
                ];
                self.tell("tear", &id, seat, &props);
            }
            _ => {}
        }
    }

    /// Where a menu is, once it is known
    fn place_of(&self, number: u32, index: usize) -> Option<Point> {
        let popup = self.popups.iter().find(|p| p.number == number)?;
        if let Some(drag) = popup.drag.filter(|d| d.level == index) {
            return Some(drag.at);
        }
        if self.is_stacked(popup) {
            return self.spot_of(popup, index);
        }
        let level = popup.levels.get(index)?;
        let anchor = level.anchor?;
        let screen = self.screen_of(anchor);
        if popup.stays && !popup.is_passive && index == 0 {
            return Some(place::within(
                popup.moved.unwrap_or((anchor.x, anchor.y)),
                screen,
            ));
        }
        let size = level.size?;
        if index > 0 {
            if self.is_turned(popup) {
                let (x, y) = self.placed_turned(place::beside_turned, anchor, size, screen);
                let before = popup
                    .stays
                    .then(|| self.place_of(number, index - 1))
                    .flatten();
                let screen = screen.exchanged();
                let x = before.map_or(x, |(x, _)| place::up_to_the_end(x, size.0, screen));
                return Some((x, y));
            }
            let (x, y) = placed(place::beside, anchor, size, screen);
            let above = popup
                .stays
                .then(|| self.place_of(number, index - 1))
                .flatten();
            // All of them have a title, so they are as high as the one that they are from.
            let y = above.map_or(y, |(_, y)| place::up_to_the_end(y, size.1, screen));
            return Some((x, y));
        }
        // Not below the keyboard of a phone, which is there while someone types
        let screen = match popup.is_passive {
            true => self.free(screen),
            false => screen,
        };
        // A button whose label goes down has the items next to it, as the next line would be.
        if self.is_turned(popup) && anchor.h > anchor.w {
            return Some(self.placed_turned(place::below_turned, anchor, size, screen));
        }
        let (x, y) = match self.is_turned(popup) {
            true => self.placed_turned(place::below, anchor, size, screen),
            false => placed(place::below, anchor, size, screen),
        };
        let is_choice = self.tree.get(&popup.id).is_some_and(|p| is(p, "choice"));
        if !is_choice || !self.has_lists() {
            return Some((x, y));
        }
        // Without the space that menus have there
        let gap = if y > anchor.y {
            -place::GAP
        } else {
            place::GAP
        };
        Some((x, y + gap))
    }

    /// Someone is done with a popup.
    fn close(&mut self, number: u32, reason: &str) {
        self.close_with(number, vec![val("reason", reason)]);
    }

    /// Someone has pressed next to it, which may be a second press on what has opened it.
    fn press_outside(&mut self, popup: u32, props: &[Prop]) {
        if let Some(open) = self.popup(popup).filter(|p| p.stays) {
            return open.rest();
        }
        let mut told = vec![val("reason", "dismissed")];
        for (name, from) in [("x", "client-x"), ("y", "client-y")] {
            told.extend(get(props, from).map(|at| val(name, at)));
        }
        self.close_with(popup, told);
    }

    fn close_with(&mut self, number: u32, told: Vec<Prop>) {
        let Some(popup) = self.popup(number).filter(|p| !p.is_closed) else {
            return;
        };
        popup.is_closed = true;
        let (id, seat) = (popup.id.clone(), popup.seat.clone());
        self.tell("close", &id, seat, &told);
    }

    /// Make an item the current one, and show what is in it if `opens`.
    fn select(&mut self, number: u32, level: usize, index: usize, opens: bool) {
        let Some(popup) = self.popup(number) else {
            return;
        };
        popup.next = None;
        let Some(at) = popup.levels.get_mut(level) else {
            return;
        };
        let was_current = at.current.replace(index) == Some(index);
        let has_deeper = popup.levels.len() > level + 1;
        if was_current && has_deeper {
            return;
        }
        // The menu of another title may be as large as that of this one, and then we don't hear about it again.
        let is_title = popup.titles.is_some() && level == 0;
        let old = popup.levels.get(level + 1).filter(|_| is_title);
        let (size, content) = old.map_or((None, 0.0), |l| (l.size, l.content));
        popup.levels.truncate(level + 1);
        let seat = popup.seat.clone();
        let popup = self.popups.iter().find(|p| p.number == number);
        let items = popup
            .map(|p| self.items(&p.levels[level]))
            .unwrap_or_default();
        let item = items.get(index).map(|i| (*i).clone());
        let Some(item) = item.filter(|i| opens && is_usable(i) && has_more(i)) else {
            return;
        };
        let (menu, after) = match is_elsewhere(&item) {
            true => {
                let menu = byo_kit::bar::whole(text(&item, "from"), &item);
                (menu, Some(item.id))
            }
            false => (item.id, None),
        };
        // Those that aren't items are always filled.
        let kind = self.tree.get(&menu).and_then(|m| m.kind.as_type());
        if kind == Some("menu-item") {
            self.tell("open-menu", &menu, seat, &[]);
        }
        let popup = self.popup(number).expect("it was there");
        let deeper = Level {
            menu,
            after,
            has_app_items: popup.levels[level].has_app_items,
            size,
            content,
            ..Level::default()
        };
        popup.levels.push(deeper);
        let popup = self.popups.iter().find(|p| p.number == number);
        if popup.is_some_and(|p| self.is_stacked(p)) && !is_title {
            // It takes the place of this one, so nothing has to be measured.
            return;
        }
        self.measure(
            &draw::item_id(number, level, index),
            number,
            Place::Level(level + 1),
        );
    }

    /// Whether the pointer goes to the submenu of `level`: it is in the triangle between where it
    /// was and the side of the submenu that is closer.
    fn is_aiming(&self, number: u32, level: usize) -> bool {
        let popup = self.popups.iter().find(|p| p.number == number);
        let deeper = popup.and_then(|p| p.levels.get(level + 1));
        let (Some(popup), Some(deeper)) = (popup, deeper) else {
            return false;
        };
        let (Some(anchor), Some(size)) = (deeper.anchor, deeper.size) else {
            // It isn't there yet, so nobody can go to it.
            return false;
        };
        let screen = self.screen_of(anchor);
        let (w, h) = size;
        let (Some((_, from)), Some((_, to))) = (popup.trail.front(), popup.trail.back()) else {
            return false;
        };
        if self.is_turned(popup) {
            let (x, y) = self.placed_turned(place::beside_turned, anchor, size, screen);
            return place::aims_at_turned(*from, *to, Rect { x, y, w, h });
        }
        let (x, y) = placed(place::beside, anchor, size, screen);
        place::aims_at(*from, *to, Rect { x, y, w, h })
    }

    /// Remember where the pointer is.
    fn follow(&mut self, number: u32, props: &[Prop], now: Instant) -> Option<Point> {
        let point = (
            byo_kit::props::number(props, "client-x")?,
            byo_kit::props::number(props, "client-y")?,
        );
        self.last_point = Some(point);
        let popup = self.popup(number)?;
        popup.first.get_or_insert((now, point));
        // One that has been there for long is as good as one that came just now.
        while popup.trail.len() > 1 && now.duration_since(popup.trail[1].0) >= TRAIL {
            popup.trail.pop_front();
        }
        popup.trail.push_back((now, point));
        Some(point)
    }

    /// A button was released that opened the menu when it was pressed, and was held since. Without a movement or some time, it
    /// was a click, after which the menu stays.
    fn is_held(&mut self, number: u32, props: &[Prop], now: Instant) -> Option<Point> {
        let to = self.follow(number, props, now)?;
        let (since, from) = self.popup(number)?.first?;
        let popup = self.popups.iter().find(|p| p.number == number)?;
        let is_phone = self.is_phone(popup);
        let still = if is_phone { phone::STILL } else { STILL };
        let has_moved = (to.0 - from.0).hypot(to.1 - from.1) > still;
        // Holding something is how one opens a menu there, so that alone doesn't choose anything.
        let was_long = !is_phone && now.duration_since(since) >= HOLD;
        (has_moved || was_long).then_some(to)
    }

    /// Choose what the button was released on, unless it was also pressed there. That is a click, which comes next.
    fn release(&mut self, number: u32, at: (usize, usize), props: &[Prop], now: Instant) {
        let pressed = self.popup(number).and_then(|p| p.pressed.take());
        let is_drag = match pressed {
            Some(pressed) => pressed != at,
            None => self.is_held(number, props, now).is_some(),
        };
        if is_drag {
            self.choose(number, at.0, at.1);
        }
    }

    /// The button was released next to the menu. It stays if that was where it was opened.
    fn release_outside(&mut self, number: u32, props: &[Prop], now: Instant) {
        let pressed = self.popup(number).and_then(|p| p.pressed.take());
        let Some(point) = self.is_held(number, props, now) else {
            return;
        };
        let Some(popup) = self.popup(number) else {
            return;
        };
        let bar = popup.bar.iter().filter_map(|(_, r)| *r);
        let opener = popup.levels.first().and_then(|l| l.anchor);
        let is_there = bar.chain(opener).any(|r| r.has(point));
        if pressed.is_none() && !is_there && !popup.stays {
            self.close(number, "dismissed");
        }
    }

    /// Show the menu next to it in the menu bar.
    fn switch(&mut self, number: u32, forwards: bool) {
        let Some(popup) = self.popups.iter().find(|p| p.number == number) else {
            return;
        };
        let count = popup.bar.len();
        let at = popup
            .bar
            .iter()
            .position(|(b, _)| Some(b) == popup.at.as_ref());
        let Some(at) = at.filter(|_| count > 1) else {
            return;
        };
        let to = (at + if forwards { 1 } else { count - 1 }) % count;
        self.switch_to(number, to);
    }

    /// The owner puts another popup in the place of this one.
    fn switch_to(&mut self, number: u32, to: usize) {
        let Some(popup) = self.popup(number).filter(|p| !p.is_closed) else {
            return;
        };
        let name = popup.bar[to].0.clone();
        if popup.at.as_ref() != Some(&name) {
            popup.at = Some(name.clone());
            let (id, seat) = (popup.id.clone(), popup.seat.clone());
            self.tell("switch", &id, seat, &[val("to", name)]);
        }
    }

    /// What is said about a popup when someone chooses something in it
    fn about(&self, popup: &Popup) -> Vec<Prop> {
        let mut about: Vec<Prop> = popup.window.iter().map(|w| val("window", &**w)).collect();
        about.extend(popup.seat.iter().map(|s| val("seat", &**s)));
        // What it opens comes out of whatever has opened the menu, as that is still there afterwards.
        let opener = popup.levels.first().and_then(|l| l.anchor);
        let opener = opener.filter(|r| r.w > 0.0 && r.h > 0.0);
        about.extend(opener.map(|Rect { x, y, w, h }| {
            let place = format!("{x:.1} {y:.1} {w:.1} {h:.1}");
            val("from", place)
        }));
        about
    }

    fn choose(&mut self, number: u32, level: usize, index: usize) {
        let Some(popup) = self.popups.iter().find(|p| p.number == number) else {
            return;
        };
        let Some(at) = popup.levels.get(level) else {
            return;
        };
        let is_open = popup.levels.len() > level + 1 && at.current == Some(index);
        let shuts = popup.stays && is_open;
        let Some(item) = self.items(at).get(index).map(|i| (*i).clone()) else {
            return;
        };
        if !is_usable(&item) {
            return;
        }
        let about = self.about(popup);
        if has_more(&item) {
            match self.popup(number).filter(|_| shuts) {
                Some(popup) => popup.levels.truncate(level + 1),
                None => self.select(number, level, index, true),
            }
            return;
        }
        self.tell("activate", &item.id, None, &about);
        self.finish(number, "done");
    }

    /// Someone has pressed or released it. What was the current item still is, or what is in its
    /// place.
    fn set_alt(&mut self, has_alt: bool) {
        if self.has_alt == has_alt {
            return;
        }
        let current = |popups: &Self| -> Vec<Vec<Option<(usize, String)>>> {
            let of = |l: &Level| {
                let items = popups.items(l);
                l.current.and_then(|i| Some((i, items.get(i)?.id.clone())))
            };
            let popups = popups.popups.iter();
            popups.map(|p| p.levels.iter().map(of).collect()).collect()
        };
        let before = current(self);
        self.has_alt = has_alt;
        for (at, levels) in before.into_iter().enumerate() {
            for (level, was) in levels.into_iter().enumerate() {
                let items = self.items(&self.popups[at].levels[level]);
                let new = was.map(|(index, id)| {
                    let same = items.iter().position(|i| i.id == id);
                    // Those that come first are there either way.
                    same.unwrap_or(index.min(items.len().saturating_sub(1)))
                });
                self.popups[at].levels[level].current = new;
            }
        }
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, view: &str, props: &[Prop], now: Instant) -> bool {
        if (kind, view) == ("resize", "screen") {
            let side = |name| number(props, name).unwrap_or(0.0);
            self.screen = (side("width"), side("height"));
            self.close_all();
            return true;
        }
        if self.native_event(kind, view, props) {
            return true;
        }
        let Some((popup, level, index)) = draw::parse_id(view) else {
            return false;
        };
        let mut stays = false;
        if let Some(open) = self.popup(popup).filter(|p| p.stays) {
            // Anyone can use it.
            open.seat = get(props, "seat").map(str::to_owned).or(open.seat.take());
            // Its submenus open if one presses something, and then also by pointing at others.
            stays = open.levels.len() == 1;
        }
        match (draw::is_title(view), level) {
            (Some(true), Some(level)) => {
                self.title_event(popup, level, kind, props);
                return true;
            }
            (Some(false), _) => {
                if kind == "click" {
                    self.close(popup, "dismissed");
                }
                return true;
            }
            _ => {}
        }
        let open = self.popups.iter().find(|p| p.number == popup);
        if open.is_some_and(|p| self.is_stacked(p)) {
            let index = match view.ends_with("-back") {
                true => Some(phone::BACK),
                false => index,
            };
            if self.phone_event(popup, (level, index), kind, props, now) {
                return true;
            }
        }
        let alt = (get(props, "key") == Some("Alt")).then_some(kind == "keydown");
        if alt.is_some() || kind.starts_with("pointer") || kind.starts_with("key") {
            self.set_alt(alt.unwrap_or(byo_kit::props::has(props, "mod-alt")));
        }
        match (kind, level, index) {
            ("keyup", ..) => {}
            ("pointerdown", None, _) => self.press_outside(popup, props),
            ("pointerdown", Some(level), Some(index)) => {
                if let Some(open) = self.popup(popup) {
                    open.pressed = Some((level, index));
                }
            }
            ("pointerup", Some(level), Some(index)) => {
                self.release(popup, (level, index), props, now);
            }
            ("pointerup", None, _) => self.release_outside(popup, props, now),
            ("pointermove", None, _) => {
                let point = self.follow(popup, props, now);
                let open = self.popup(popup);
                let over = open.zip(point).and_then(|(open, point)| {
                    let is_over = |(_, r): &(_, Option<Rect>)| r.is_some_and(|r| r.has(point));
                    open.bar.iter().position(is_over)
                });
                if let Some(over) = over {
                    self.switch_to(popup, over);
                }
            }
            ("pointermove", Some(level), None) => {
                self.follow(popup, props, now);
                let is_aiming = self.is_aiming(popup, level);
                let Some(open) = self.popup(popup) else {
                    return true;
                };
                match open.next {
                    Some((_, at, index)) if at == level && is_aiming => {
                        open.next = Some((now + PATIENCE, level, index));
                    }
                    Some((_, at, index)) if at == level => {
                        self.select(popup, level, index, true);
                    }
                    _ => {}
                }
            }
            // Nothing below it should get that.
            ("pointerdown", ..) => {}
            ("resize", Some(level), None) => {
                let side = |name| number(props, name).unwrap_or(0.0);
                let size = (side("width"), side("height"));
                if let Some(popup) = self.popup(popup)
                    && let Some(level) = popup.levels.get_mut(level)
                {
                    level.size = Some(size);
                    level.content = number(props, "content-height").unwrap_or(0.0);
                }
            }
            ("pointerenter", Some(level), Some(index)) => {
                self.follow(popup, props, now);
                let is_aiming = self.is_aiming(popup, level);
                let Some(open) = self.popup(popup) else {
                    return true;
                };
                let at = open.levels.get(level).and_then(|l| l.current);
                if is_aiming && at != Some(index) {
                    open.next = Some((now + PATIENCE, level, index));
                } else {
                    self.select(popup, level, index, !stays);
                }
            }
            ("pointerleave", Some(_), Some(_)) => {
                if let Some(open) = self.popup(popup) {
                    open.next = None;
                    // Only what leads to a submenu stays marked.
                    if let Some(last) = open.levels.last_mut() {
                        last.current = None;
                    }
                }
            }
            ("click", Some(level), Some(index)) => self.choose(popup, level, index),
            ("keydown", None, _) => self.key(popup, get(props, "key").unwrap_or_default(), now),
            _ => return false,
        }
        true
    }

    fn key(&mut self, number: u32, key: &str, now: Instant) {
        let popup = self.popups.iter().find(|p| p.number == number);
        let is_turned = popup.is_some_and(|p| self.is_turned(p));
        // Submenus are to the left then, or below if items are next to each other.
        let is_from_right = is_turned && self.is_from_right();
        let key = match key {
            "ArrowLeft" if is_from_right => "ArrowDown",
            "ArrowRight" if is_from_right => "ArrowUp",
            "ArrowLeft" if is_turned => "ArrowUp",
            "ArrowRight" if is_turned => "ArrowDown",
            "ArrowUp" if is_turned => "ArrowLeft",
            "ArrowDown" if is_turned => "ArrowRight",
            "ArrowLeft" if is_mirrored() => "ArrowRight",
            "ArrowRight" if is_mirrored() => "ArrowLeft",
            key => key,
        };
        if self.title_key(number, key, now) {
            return;
        }
        let Some(popup) = self.popups.iter().find(|p| p.number == number) else {
            return;
        };
        let level = popup.levels.len() - 1;
        let last = &popup.levels[level];
        let items = self.items(last);
        let usable: Vec<usize> = (0..items.len()).filter(|i| is_usable(items[*i])).collect();
        let current = last.current;
        let at = usable.iter().position(|i| Some(*i) == current);
        let to = match key {
            "ArrowDown" => at.map_or(usable.first(), |at| usable.get((at + 1) % usable.len())),
            "ArrowUp" => at.map_or(usable.last(), |at| {
                usable.get((at + usable.len() - 1) % usable.len())
            }),
            "Home" => usable.first(),
            "End" => usable.last(),
            "Escape" | "ArrowLeft" if level > 0 => {
                self.popup(number).expect("it was there").levels.pop();
                return;
            }
            "ArrowLeft" => return self.switch(number, false),
            "Escape" | "Tab" => return self.close(number, "dismissed"),
            "ArrowRight" | "Enter" | " " => {
                let Some(current) = current else {
                    if key == "ArrowRight" {
                        self.switch(number, true);
                    }
                    return;
                };
                let opens = items.get(current).is_some_and(|i| has_more(i));
                if opens {
                    self.select(number, level, current, true);
                    let mut popups = self.popups.iter();
                    let popup = popups.find(|p| p.number == number);
                    let Some(opened) = popup.and_then(|p| p.levels.get(level + 1)) else {
                        return;
                    };
                    // It may be filled later.
                    let first = self.items(opened).iter().position(|i| is_usable(i));
                    if let Some(popup) = self.popup(number) {
                        popup.levels[level + 1].current = Some(first.unwrap_or(0));
                    }
                } else if key != "ArrowRight" {
                    self.choose(number, level, current);
                } else {
                    self.switch(number, true);
                }
                return;
            }
            key if key.chars().count() == 1 => {
                let key = key.to_lowercase();
                let starts =
                    |i: &&usize| text(items[**i], "label").to_lowercase().starts_with(&key);
                let after = usable.iter().filter(|i| current.is_some_and(|c| **i > c));
                let mut all = after.chain(&usable);
                all.find(starts)
            }
            _ => return,
        };
        let Some(to) = to.copied() else {
            return;
        };
        self.select(number, level, to, false);
        let id = draw::item_id(number, level, to);
        self.out.batch(|em| em.message("reveal", &id, &[]));
    }

    fn measured(&mut self, seq: u64, props: &[Prop]) {
        let Some((popup, place)) = self.measures.remove(&seq) else {
            return;
        };
        let side = |name| number(props, name);
        let rect = (|| {
            Some(Rect {
                x: side("x")?,
                y: side("y")?,
                w: side("width")?,
                h: side("height")?,
            })
        })();
        let level = match place {
            Place::Level(level) => level,
            Place::Bar(at) => {
                if let Some(name) = self.popup(popup).and_then(|p| p.bar.get_mut(at)) {
                    name.1 = rect;
                }
                return;
            }
        };
        // A button that went into the menu of its toolbar isn't seen, so it opens where that was chosen.
        let is_hidden = |r: &Rect| r.w <= 0.0 && r.h <= 0.0;
        let is_lost = rect.as_ref().is_some_and(is_hidden);
        let rect = match rect.filter(is_hidden).and(self.last_point) {
            Some((x, y)) => Some(Rect {
                x,
                y,
                ..Rect::default()
            }),
            None => rect,
        };
        if rect.is_none() {
            // What it was for is gone.
            return self.close(popup, "dismissed");
        }
        if let Some(popup) = self.popup(popup)
            && let Some(level) = popup.levels.get_mut(level)
        {
            level.anchor = rect;
            level.is_lost = is_lost;
        }
    }

    fn update(&mut self, commands: Vec<Command>, now: Instant) {
        let mut objects = Vec::new();
        for command in commands {
            match command {
                Command::Event {
                    kind,
                    seq,
                    id,
                    props,
                } => {
                    let kind = kind.as_str();
                    let view = id.rsplit(':').next().unwrap_or(&id);
                    let handled = self.event(kind, view, &props, now).to_string();
                    self.out
                        .batch(|em| byo_write!(em, !ack {kind} {seq} handled={handled}));
                }
                Command::Response {
                    kind, seq, props, ..
                } if kind.as_str() == "measure" => {
                    self.measured(seq, &props);
                }
                Command::Upsert { .. }
                | Command::Patch { .. }
                | Command::Destroy { .. }
                | Command::Push { .. }
                | Command::Pop => objects.push(command),
                _ => {}
            }
        }
        if objects.is_empty() {
            return;
        }
        for command in &objects {
            self.native.types.learn(command);
        }
        let screens = objects.iter().filter(|c| self.known.apply(c)).count();
        if screens > 0 {
            self.close_all();
        }
        // Items can come and go while someone is about to choose one.
        let mut chosen = Vec::new();
        for popup in &self.popups {
            for (n, level) in popup.levels.iter().enumerate() {
                let item = level
                    .current
                    .and_then(|i| self.items(level).into_iter().nth(i));
                chosen.extend(item.map(|item| (popup.number, n, item.id.clone())));
            }
        }
        self.tree.apply(&objects, str::to_owned, |_, _| ());
        let tree = &self.tree;
        let style = tree.objects_of_type("key-bindings").pop();
        self.keys = KeyStyle::from_name(style.map(|s| text(s, "style")));
        self.popups.retain(|p| tree.get(&p.id).is_some());
        for popup in &mut self.popups {
            let gone = popup
                .levels
                .iter()
                .position(|l| tree.get(&l.menu).is_none());
            // A menu can still be on its way.
            popup.levels.truncate(gone.unwrap_or(usize::MAX).max(1));
        }
        for (number, n, id) in chosen {
            let Some(at) = self.popups.iter().position(|p| p.number == number) else {
                continue;
            };
            let Some(level) = self.popups[at].levels.get(n) else {
                continue;
            };
            let current = self.items(level).iter().position(|i| i.id == id);
            self.popups[at].levels[n].current = current;
        }
        for command in &objects {
            match command {
                Command::Upsert { kind, id, .. } if kind == "popup" => {
                    self.open(&id.to_string(), now);
                    self.mark_option(id);
                }
                Command::Patch { kind, id, props }
                    if kind == "popup" && props.iter().any(|p| p.key() == "current") =>
                {
                    self.mark_option(id);
                }
                _ => {}
            }
        }
    }

    /// Show which item of a passive one is the current one, as its owner has the keys.
    fn mark_option(&mut self, id: &str) {
        let Some(at) = self.popups.iter().position(|p| p.id == id && p.is_passive) else {
            return;
        };
        let object = self.tree.get(&id.to_owned());
        let current = object.map_or("", |o| text(o, "current"));
        let current = match id.split_once(':') {
            Some((client, _)) if !current.contains(':') => format!("{client}:{current}"),
            _ => current.to_owned(),
        };
        let items = self.items(&self.popups[at].levels[0]);
        let index = items.iter().position(|i| i.id == current);
        let popup = &mut self.popups[at];
        popup.levels[0].current = index;
        self.reveals = index.map(|i| draw::item_id(popup.number, 0, i));
    }

    /// Show the item that the pointer has stayed on.
    fn wait(&mut self, now: Instant) {
        let is_due = |p: &&Popup| !p.is_closed && p.due().is_some_and(|at| at <= now);
        let due = self.popups.iter().filter(is_due);
        let due: Vec<_> = due
            .map(|p| (p.number, p.next, self.is_stacked(p)))
            .collect();
        for (number, next, is_stacked) in due {
            if is_stacked {
                self.phone_wait(number, now);
            } else if let Some((_, level, index)) = next {
                self.select(number, level, index, true);
            }
        }
    }

    fn draw(&mut self) {
        let shown = self.popups.iter().filter(|p| !p.is_closed);
        let shown = shown.filter(|p| !self.is_native(p));
        let parts: Vec<_> = shown.flat_map(|p| draw::popup(self, p)).collect();
        let is_new = |id: &str| !self.drawn.has(id);
        let new: Vec<_> = (self.popups.iter())
            .filter(|p| !p.is_closed && !p.stays && is_new(&draw::popup_id(p.number)))
            .filter(|p| !self.is_native(p))
            .map(|p| (draw::popup_id(p.number), p.seat.clone()))
            .collect();
        let mut page = Page::new(());
        self.drawn.update("all", parts, &mut page);
        self.draw_native(&mut page);
        for (id, seat) in new {
            page.focus(&id, seat.as_deref().unwrap_or_default());
        }
        if let Some(id) = self.reveals.take() {
            page.message("reveal", &id, &[]);
        }
        page.send(&self.out);
    }
}

/// Until the input ends
pub fn run(io: Io, _args: Vec<String>) -> i32 {
    let mut popups = Popups::new(SharedOut::new(io.output));
    popups.start();
    let (sender, inputs) = mpsc::channel();
    std::thread::spawn(move || {
        // Nobody listens any more if everything ends.
        byo_kit::input::read_from(io.input, |commands| drop(sender.send(commands)));
    });
    loop {
        popups.draw();
        let open = popups.popups.iter().filter(|p| !p.is_closed);
        let next = open.filter_map(Popup::due).min();
        let wait = next.map_or(Duration::from_secs(3600), |at| {
            at.saturating_duration_since(Instant::now())
        });
        match inputs.recv_timeout(wait) {
            Ok(commands) => popups.update(commands, Instant::now()),
            Err(RecvTimeoutError::Timeout) => popups.wait(Instant::now()),
            Err(RecvTimeoutError::Disconnected) => return 0,
        }
    }
}

fn number_of(props: &[Prop], name: &str) -> f64 {
    number(props, name).unwrap_or(0.0)
}

#[cfg(test)]
mod tests;

//! The pinned apps, and what people do with them: open, move, and put into folders. The menu shows them, and so does the desktop
//! if someone wants that. Both have the same ones.
//!
//! All that a pointer does goes to the view that they are in, and what it is on is found by where it is, as an app that is
//! moved out of its folder must not lose the pointer.

use std::time::Instant;

use byo::Prop;
use byo_kit::mirror;
use byo_kit::order;
use byo_kit::out::val;
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_kit::scrolls::{Scroll, Wheel};
use byo_kit::tr;

use super::draw::{self, Drawn};
use super::grid::{Aim, Grid};
use super::{PINNED, Style};
use crate::home::FolderDoes;
use crate::home::pages::{self, IN_FOLDER, Pages, Tile};
use crate::reorder::TYPE;
use crate::{Does, Found, Launcher, local, text};

/// How many are pinned before anyone has chosen some
const USUAL: usize = 20;

/// How far outside something can be that is dragged. Further away, it goes back to where it was.
const OUT: f64 = 40.0;
/// Something that is dragged gets to the page next to this one so close to the side.
const EDGE: f64 = 28.0;
/// How far pages have to be moved until it is the next one
const TURNS: f64 = 50.0;

/// How large they are on the desktop and in the full screen: the least that each needs, and its icon
const ON_DESKTOP: ((f64, f64), f64) = ((104.0, 104.0), 52.0);
const IN_FULL_SCREEN: ((f64, f64), f64) = ((124.0, 120.0), 64.0);
/// The same in the styles where they are in a column
const IN_LIST: (f64, f64) = (32.0, 24.0);
const IN_COLUMNS: (f64, f64) = (40.0, 32.0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum At {
    Menu,
    Desktop,
}

impl At {
    /// The view that gets what the pointer does, and the start of the IDs of all that belongs to it
    pub fn view(self) -> &'static str {
        match self {
            Self::Menu => "pins",
            Self::Desktop => "desk",
        }
    }

    pub fn id(self, part: &str) -> String {
        format!("{}-{part}", self.view())
    }

    /// Whose view this is, and what is after its name
    fn of(view: &str) -> Option<(Self, &str)> {
        [Self::Menu, Self::Desktop].into_iter().find_map(|at| {
            let rest = view.strip_prefix(at.view())?;
            let part = rest.strip_prefix('-');
            (rest.is_empty() || part.is_some()).then(|| (at, part.unwrap_or_default()))
        })
    }
}

/// What someone moves to another place
#[derive(Debug)]
pub(super) struct Carried {
    pub tile: Tile,
    /// Everything without it
    pages: Pages,
    /// The page and the place there that others leave free for it
    place: (usize, usize),
    /// The first app of what it would become a folder with
    pub joins: Option<String>,
    /// It is too far away, so nothing would happen.
    is_out: bool,
    /// The side that it is at, which has turned the page already
    side: isize,
}

/// Something that was pressed. There is only one at a time, whoever it is.
#[derive(Debug)]
struct Press {
    seat: Option<String>,
    from: (f64, f64),
    /// Where the pointer is in the icon
    inside: (f64, f64),
    tile: Option<Tile>,
    is_touch: bool,
    /// A finger moves pages, unless it was held before.
    is_held: bool,
    carried: Option<Carried>,
}

#[derive(Default)]
pub struct Board {
    /// Once that is known
    pub(super) size: Option<(f64, f64)>,
    pub(super) page: usize,
    /// The first app of the folder that is open
    pub(super) folder: Option<String>,
    /// Its name gets the focus once it is there.
    pub(super) is_naming: bool,
    press: Option<Press>,
    /// It was let go just now, and that may still become a click.
    was_carried: bool,
    wheel: Wheel,
    /// How far fingers on a touchpad have moved, and whether that has turned the page
    scrolled: f64,
    has_turned: bool,
    pub(super) drawn: Drawn,
}

impl Board {
    /// One of the same size where nothing has happened yet
    pub(super) fn anew(&self) -> Self {
        Self {
            size: self.size,
            ..Self::default()
        }
    }

    pub(super) fn carried(&self) -> Option<&Carried> {
        self.press.as_ref().and_then(|p| p.carried.as_ref())
    }
}

/// The apps in them, in the same order
fn names(pages: &Pages) -> Vec<String> {
    let tiles = pages.iter().flatten();
    tiles.flat_map(|t| t.apps().iter().cloned()).collect()
}

/// What was all on one page, on as many as before: each begins with what it began with.
fn paged_as(all: Vec<Tile>, old: &Pages) -> Pages {
    let starts: Vec<&str> = old
        .iter()
        .skip(1)
        .filter_map(|p| p.first())
        .map(Tile::key)
        .collect();
    let mut pages = vec![Vec::new()];
    for tile in all {
        if starts.iter().any(|start| tile.has(start)) {
            pages.push(Vec::new());
        }
        pages.last_mut().expect("there is one").push(tile);
    }
    pages
}

impl Launcher {
    // -- What is where ----------------------------------------------------------------------------

    fn chosen_pins(&self) -> Pages {
        if let Some(chosen) = &self.start.chosen {
            return chosen.clone();
        }
        let of = |a: &crate::Object| (local(&a.id).to_owned(), text(a, "categories").to_owned());
        let apps: Vec<(String, String)> = self.apps().into_iter().map(of).collect();
        // What people need the most is also what the first page of a phone begins with.
        let mut first = pages::usual(&apps).swap_remove(0);
        first.truncate(USUAL);
        vec![first]
    }

    /// Without those that aren't installed
    pub fn pinned(&self) -> Pages {
        self.fitted(&self.chosen_pins(), usize::MAX)
    }

    fn fitted(&self, all: &Pages, capacity: usize) -> Pages {
        let apps = self.apps();
        let mut there = names(all);
        there.retain(|name| apps.iter().any(|a| local(&a.id) == name));
        pages::shown(all, &there, capacity)
    }

    pub(super) fn grid_of(&self, at: At) -> Grid {
        let size = self.start.board(at).size;
        let width = |usual: f64| size.map_or(usual, |(width, _)| width);
        match (at, self.start.style) {
            (At::Desktop, _) => {
                let ((width, height), (cell, icon)) = ((self.width, self.height), ON_DESKTOP);
                Grid::pages(size.unwrap_or((width, height - 120.0)), cell, icon)
            }
            (At::Menu, Style::Menu) => Grid::tiles(width(520.0)),
            (At::Menu, Style::List) => Grid::list(width(248.0), IN_LIST.0, IN_LIST.1),
            (At::Menu, Style::TwoColumns) => Grid::list(width(260.0), IN_COLUMNS.0, IN_COLUMNS.1),
            (At::Menu, Style::FullScreen) => {
                let usual = (self.width.min(1100.0), (self.height - 320.0).max(120.0));
                let (cell, icon) = IN_FULL_SCREEN;
                Grid::pages(size.unwrap_or(usual), cell, icon)
            }
        }
    }

    /// The folder that is open: its name and its apps
    pub(super) fn open_pins(&self, at: At) -> Option<(String, Vec<String>)> {
        let key = self.start.board(at).folder.as_deref()?;
        match self
            .pinned()
            .into_iter()
            .flatten()
            .find(|t| t.key() == key)?
        {
            Tile::Folder { name, apps } => Some((name, apps)),
            Tile::App(_) => None,
        }
    }

    /// The same as `pinned`, on pages that fit, or all on one if there are none
    fn all_pages(&self, at: At) -> Pages {
        let grid = self.grid_of(at);
        let all = match grid.rows {
            Some(_) => self.chosen_pins(),
            None => vec![self.pinned().concat()],
        };
        self.fitted(&all, grid.capacity())
    }

    /// What one sees, and the page and place that are free for what someone moves
    pub(super) fn arranged_pins(&self, at: At) -> (Pages, Option<(usize, usize)>) {
        let capacity = self.grid_of(at).capacity();
        if let Some(carried) = self.start.board(at).carried() {
            let (page, place) = carried.place;
            let pages = carried.pages.clone();
            let pages = pages::insert(pages, page, place, carried.tile.clone(), capacity);
            let gap = pages::find(&pages, carried.tile.key());
            return (pages, gap);
        }
        if let Some((_, apps)) = self.open_pins(at) {
            let all = vec![apps.into_iter().map(Tile::App).collect()];
            return (self.fitted(&all, capacity), None);
        }
        (self.all_pages(at), None)
    }

    /// Those on the page that one sees
    pub(super) fn tiles_shown(&self, at: At) -> Vec<Tile> {
        let mut pages = self.arranged_pins(at).0;
        let page = self.start.board(at).page;
        if page < pages.len() {
            pages.swap_remove(page)
        } else {
            Vec::new()
        }
    }

    fn tile_at(&self, at: At, point: (f64, f64)) -> Option<(usize, Tile)> {
        let place = self.grid_of(at).hit(point)?;
        let tile = self.tiles_shown(at).get(place).cloned()?;
        Some((place, tile))
    }

    // -- Changing them ----------------------------------------------------------------------------

    fn save_pins(&mut self, mut pages: Pages) {
        pages.retain(|p| !p.is_empty());
        // Those that aren't installed now come back if they are.
        let is_there = |app: &String| pages.iter().flatten().any(|t| t.has(app));
        let old = names(self.start.chosen.as_ref().unwrap_or(&Vec::new()));
        let is_gone = |app: &String| self.app(app).is_none() && !is_there(app);
        let gone: Vec<Tile> = old.into_iter().filter(is_gone).map(Tile::App).collect();
        match pages.last_mut() {
            Some(last) => last.extend(gone),
            None => pages.push(gone),
        }
        let props = [val("value", pages::write(&pages)), val("type", "list")];
        self.out.batch(|em| em.message("set", PINNED, &props));
        self.start.chosen = Some(pages);
    }

    pub fn pin(&mut self, app: &str, is_pinned: bool) {
        let mut pages = pages::without(self.pinned(), &[app.to_owned()]);
        if is_pinned {
            let last = pages.len().saturating_sub(1);
            let tile = Tile::App(app.to_owned());
            pages = pages::insert(pages, last, usize::MAX, tile, usize::MAX);
        }
        self.save_pins(pages);
    }

    /// What the menu of an app says about that, while one sees pinned apps somewhere
    pub fn pin_item(&self, app: &str) -> Option<(Option<Does>, String, bool)> {
        if self.home.is_on || !(self.is_open || self.start.on_desktop) {
            return None;
        }
        let is_pinned = self.pinned().iter().flatten().any(|t| t.has(app));
        let label = if is_pinned { tr!("Unpin") } else { tr!("Pin") };
        Some((Some(Does::Pin(!is_pinned)), label.to_owned(), false))
    }

    pub fn do_with_pins(&mut self, key: &str, does: FolderDoes) {
        match does {
            FolderDoes::Open | FolderDoes::Rename => {
                let board = self.start.board_mut(self.start.used);
                (board.folder, board.page) = (Some(key.to_owned()), 0);
                board.is_naming = does == FolderDoes::Rename;
            }
            FolderDoes::Ungroup => {
                self.save_pins(pages::ungroup(self.pinned(), key, usize::MAX));
            }
        }
    }

    fn rename_pins(&mut self, at: At, new: &str) {
        let Some(key) = self.start.board(at).folder.clone() else {
            return;
        };
        let new = new.trim();
        let mut pages = self.pinned();
        let folder = pages.iter_mut().flatten().find(|t| t.key() == key);
        if let Some(Tile::Folder { name, .. }) = folder
            && !new.is_empty()
            && name.as_str() != new
        {
            new.clone_into(name);
            self.save_pins(pages);
        }
    }

    pub(super) fn close_pins_folder(&mut self, at: At) {
        let pages = self.all_pages(at);
        let board = self.start.board_mut(at);
        if let Some(key) = board.folder.take() {
            board.page = pages::find(&pages, &key).map_or(0, |(page, _)| page);
        }
    }

    // -- What someone does ------------------------------------------------------------------------

    /// Returns whether it was handled, or nothing if it wasn't about pinned apps.
    pub(super) fn board_event(&mut self, kind: &str, view: &str, props: &[Prop]) -> Option<bool> {
        let (at, part) = At::of(view)?;
        let is_there = match at {
            At::Menu => self.is_open,
            At::Desktop => self.start.on_desktop,
        };
        if self.home.is_on || !is_there {
            return None;
        }
        // Places are measured from where lines begin.
        let props = &*mirror::event(props);
        let of = |name| number(props, name);
        match (kind, part) {
            ("press", "back") => self.close_pins_folder(at),
            ("change", "name") => {
                self.rename_pins(at, get(props, "value").unwrap_or_default());
            }
            ("input", "name") => {}
            ("click", dot) if dot.starts_with("dot-") => {
                let to = dot["dot-".len()..].parse().unwrap_or(0);
                self.turn_pins(at, to);
            }
            // With the escape key. Otherwise the pointer has said before that it was released.
            ("dragend", "carried") => self.put_pin_back(at),
            ("resize", "") => {
                if let Some(size) = of("width").zip(of("height")) {
                    self.start.board_mut(at).size = Some(size);
                }
            }
            ("scroll", "") => self.scroll_pins(at, props, Instant::now()),
            ("pointerdown", "") => {
                self.start.used = at;
                self.press_pins(at, props);
            }
            ("pointermove", "") if self.is_pressing_pins(at, props) => {
                self.move_pins(at, (of("x")?, of("y")?), props);
            }
            ("pointerup", "") if self.is_pressing_pins(at, props) => {
                let to = (of("x")?, of("y")?);
                self.move_pins(at, to, props);
                self.release_pins(at, to);
            }
            // These don't say whose they are. After a release, there is nothing left to put back.
            ("lostpointercapture" | "pointercancel", "") => {
                self.put_pin_back(at);
                self.start.board_mut(at).press = None;
            }
            ("pointermove" | "pointerup" | "gotpointercapture", "") => {}
            ("click", "") => self.click_pins(at, props),
            _ => return None,
        }
        Some(true)
    }

    fn is_pressing_pins(&self, at: At, props: &[Prop]) -> bool {
        let press = self.start.board(at).press.as_ref();
        press.is_some_and(|p| p.seat.as_deref() == get(props, "seat"))
    }

    fn press_pins(&mut self, at: At, props: &[Prop]) {
        let seat = get(props, "seat");
        if at == At::Desktop {
            // Whoever uses these uses the desktop.
            self.ask_windows("deactivate", seat);
        }
        let of = |name| number(props, name).unwrap_or(0.0);
        let from = (of("x"), of("y"));
        let on = self.tile_at(at, from);
        match get(props, "button").unwrap_or("0") {
            "0" if self.start.board(at).carried().is_none() => {}
            "2" => {
                match on {
                    Some((place, tile)) => {
                        self.open_pin_menu(at, &tile, props);
                        // What opens from there comes out of the icon, too.
                        self.start.menu_from = self.icon_from(at, place, props);
                    }
                    None if at == At::Desktop => self.open_ground_menu(props),
                    None => {}
                }
                // A finger that has held something can move it from now on, as on a phone.
                let press = self.start.board_mut(at).press.as_mut();
                if let Some(press) = press.filter(|p| p.is_touch) {
                    press.is_held = true;
                    self.captures = true;
                }
                return;
            }
            _ => return,
        }
        let grid = self.grid_of(at);
        let is_touch = get(props, "pointer-type") == Some("touch");
        let inside = on.as_ref().map_or((0.0, 0.0), |(place, _)| {
            // Someone may have pressed the name.
            let [x, y, width, height] = grid.icon_area(*place);
            (
                (from.0 - x).clamp(0.0, width),
                (from.1 - y).clamp(0.0, height),
            )
        });
        let board = self.start.board_mut(at);
        board.was_carried = false;
        board.press = Some(Press {
            seat: seat.map(str::to_owned),
            from,
            inside,
            tile: on.map(|(_, tile)| tile),
            is_touch,
            is_held: false,
            carried: None,
        });
        // A finger may only want to scroll, where that is possible.
        self.captures = !is_touch || grid.rows.is_some();
    }

    fn move_pins(&mut self, at: At, to: (f64, f64), props: &[Prop]) {
        let Some(press) = &self.start.board(at).press else {
            return;
        };
        if press.carried.is_none() {
            let far = (to.0 - press.from.0).hypot(to.1 - press.from.1);
            let can_lift = !press.is_touch || press.is_held;
            if far < order::FAR || !can_lift || press.tile.is_none() {
                return;
            }
            self.lift_pin(at, props);
        }
        self.carry_pin(at, to);
    }

    /// What was pressed is moved from now on.
    fn lift_pin(&mut self, at: At, props: &[Prop]) {
        let Some(press) = &self.start.board(at).press else {
            return;
        };
        let Some(tile) = press.tile.clone() else {
            return;
        };
        let mut inside = press.inside;
        if mirror::is_rtl(props) {
            // Others want to know it from the left.
            inside.0 = self.grid_of(at).icon - inside.0;
        }
        if self.menu.take().is_some() {
            self.out.batch(|em| em.destroy("popup", "menu"));
        }
        self.start.cursor = None;
        // What is in a folder goes next to that at first.
        let folder = self.start.board_mut(at).folder.take();
        let pages = self.all_pages(at);
        let place = match &folder {
            Some(folder) => pages::find(&pages, folder).map(|(page, i)| (page, i + 1)),
            None => pages::find(&pages, tile.key()),
        };
        let place = place.unwrap_or_default();
        let mut page = Page::new(());
        // Under the pointer as it was before
        let mut drag = vec![
            val("types", TYPE),
            val("actions", "move"),
            val("hold", "none"),
            val("x", format!("{:.1}", 0.0 - inside.0)),
            val("y", format!("{:.1}", 0.0 - inside.1)),
        ];
        for name in ["seat", "pointer-id"] {
            drag.extend(get(props, name).map(|v| val(name, v)));
        }
        let id = at.id("carried");
        let size = self.grid_of(at).icon;
        page.put_with("drag", &id, &drag, |page| {
            draw::picture(self, &at.id("held"), &tile, size, page);
        });
        page.send(&self.out);
        let board = self.start.board_mut(at);
        board.page = place.0;
        if let Some(press) = &mut board.press {
            press.carried = Some(Carried {
                pages: pages::without(pages, tile.apps()),
                tile,
                place,
                joins: None,
                is_out: false,
                side: 0,
            });
        }
    }

    fn carry_pin(&mut self, at: At, to: (f64, f64)) {
        let grid = self.grid_of(at);
        let (pages, gap) = self.arranged_pins(at);
        let count = pages.get(self.start.board(at).page).map_or(0, Vec::len);
        let board = self.start.board_mut(at);
        let page = board.page;
        let (width, height) = board
            .size
            .unwrap_or((grid.columns as f64 * grid.cell.0, grid.height(count.max(1))));
        let Some(press) = &mut board.press else {
            return;
        };
        let middle = (
            to.0 - press.inside.0 + grid.icon / 2.0,
            to.1 - press.inside.1 + grid.icon / 2.0,
        );
        let Some(carried) = &mut press.carried else {
            return;
        };
        let side = match to.0 {
            _ if grid.rows.is_none() => 0,
            x if x < EDGE => -1,
            x if x > width - EDGE => 1,
            _ => 0,
        };
        // One page each time that it gets there
        if std::mem::replace(&mut carried.side, side) != side && side != 0 {
            let used = carried.pages.iter().rposition(|p| !p.is_empty());
            // After the last one, there is a new one.
            let last = used.map_or(0, |last| last + 1);
            let next = page.saturating_add_signed(side).min(last);
            if next != page {
                carried.place = (next, carried.pages.get(next).map_or(0, Vec::len));
                carried.joins = None;
                board.page = next;
                return;
            }
        }
        let is_in = |at: f64, long: f64| (-OUT..=long + OUT).contains(&at);
        carried.is_out = !is_in(to.0, width) || !is_in(to.1, height.max(grid.cell.1));
        if carried.is_out {
            carried.joins = None;
            return;
        }
        let tiles = pages.get(page).map_or(&[][..], Vec::as_slice);
        let is_app = matches!(carried.tile, Tile::App(_));
        let can_join = |i: usize| {
            let count = tiles.get(i).map_or(IN_FOLDER, |t| t.apps().len());
            is_app && count < IN_FOLDER
        };
        let gap = gap.filter(|(on, _)| *on == page).map(|(_, place)| place);
        match grid.aim(middle, count, gap, can_join) {
            Aim::Join(i) => carried.joins = tiles.get(i).map(|t| t.key().to_owned()),
            Aim::Place(place) => {
                (carried.place, carried.joins) = ((page, place.min(grid.capacity() - 1)), None);
            }
        }
    }

    fn release_pins(&mut self, at: At, to: (f64, f64)) {
        let arranged = self.arranged_pins(at).0;
        let is_paged = self.grid_of(at).rows.is_some();
        let Some(press) = self.start.board_mut(at).press.take() else {
            return;
        };
        let Some(carried) = press.carried else {
            // Pages go along with a finger, and with the mouse where nothing is.
            let far = to.0 - press.from.0;
            let is_free = press.tile.is_none() || press.is_touch;
            if is_paged && is_free && !press.is_held && far.abs() >= TURNS {
                self.start.board_mut(at).was_carried = true;
                self.step_pins(at, if far < 0.0 { 1 } else { -1 });
            }
            return;
        };
        self.end_pin(at);
        if carried.is_out {
            return self.turn_pins(at, self.start.board(at).page);
        }
        let pages = match &carried.joins {
            Some(joins) => {
                let app = carried.tile.key();
                let name = self.folder_name(joins, app);
                pages::join(carried.pages, joins, app, &name)
            }
            None => arranged,
        };
        let pages = match is_paged {
            true => pages,
            false => paged_as(pages.concat(), &self.pinned()),
        };
        self.save_pins(pages);
        self.turn_pins(at, self.start.board(at).page);
    }

    fn end_pin(&mut self, at: At) {
        self.start.board_mut(at).was_carried = true;
        let id = at.id("carried");
        self.out.batch(|em| em.destroy("drag", &id));
    }

    fn put_pin_back(&mut self, at: At) {
        let press = self.start.board_mut(at).press.as_mut();
        if press.and_then(|p| p.carried.take()).is_some() {
            self.start.board_mut(at).press = None;
            self.end_pin(at);
            self.turn_pins(at, self.start.board(at).page);
        }
    }

    fn click_pins(&mut self, at: At, props: &[Prop]) {
        if std::mem::take(&mut self.start.board_mut(at).was_carried)
            || get(props, "button").unwrap_or("0") != "0"
        {
            return;
        }
        let of = |name| number(props, name);
        let point = (of("x").unwrap_or(-1.0), of("y").unwrap_or(-1.0));
        let seat = get(props, "seat");
        let Some((place, tile)) = self.tile_at(at, point) else {
            // Next to them
            if self.start.board(at).folder.is_some() {
                self.close_pins_folder(at);
            } else if at == At::Menu && self.start.style == Style::FullScreen {
                self.open(false, seat);
            }
            return;
        };
        // Windows come out of the icon, and not out of all that was pressed.
        self.pressed = self.icon_from(at, place, props);
        self.use_pin(at, &tile, seat);
    }

    /// Where the icon at a place is on the screen, from an event of the view that it is in
    fn icon_from(&self, at: At, place: usize, props: &[Prop]) -> Option<String> {
        let of = |name| number(props, name);
        let [x, y, width, height] = self.grid_of(at).icon_area(place);
        let left = match mirror::is_rtl(props) {
            true => of("client-x")? - mirror::from_left(props)? + of("width")? - x - width,
            false => of("client-x")? - of("x")? + x,
        };
        let top = of("client-y")? - of("y")? + y;
        Some(format!("{left:.1} {top:.1} {width:.1} {height:.1}"))
    }

    pub(super) fn use_pin(&mut self, at: At, tile: &Tile, seat: Option<&str>) {
        match tile {
            Tile::App(app) => self.choose(&Found::App(app.clone()), seat),
            Tile::Folder { .. } => {
                let board = self.start.board_mut(at);
                (board.folder, board.page) = (Some(tile.key().to_owned()), 0);
            }
        }
    }

    pub(super) fn pin_view(&mut self, at: At, tile: &Tile) -> String {
        at.id(&format!("tile-{}", self.number(tile.key())))
    }

    /// Next to all icons on the desktop
    fn open_ground_menu(&mut self, props: &[Prop]) {
        let place = ["x", "y"].map(|n| {
            let name = format!("client-{n}");
            val(n, get(props, &name).unwrap_or("0"))
        });
        let files = Does::Set(super::ON_DESKTOP, "false");
        let all = [(Some(files), tr!("Show Files on Desktop").to_owned(), false)];
        self.show_menu("", &all, &place, get(props, "seat"));
    }

    /// `props` are those of what someone has pressed, if that was with a pointer.
    pub(super) fn open_pin_menu(&mut self, at: At, tile: &Tile, props: &[Prop]) {
        self.start.used = at;
        let seat = get(props, "seat");
        let place = match has(props, "client-x") {
            true => ["x", "y"]
                .map(|n| {
                    let name = format!("client-{n}");
                    val(n, get(props, &name).unwrap_or("0"))
                })
                .to_vec(),
            false => vec![val("at", self.pin_view(at, tile))],
        };
        let key = tile.key().to_owned();
        if let Tile::App(_) = tile {
            return self.open_menu(&key, &place, seat);
        }
        let item = |does, label: &str| (Some(Does::Folder(does)), label.to_owned(), false);
        let all = [
            item(FolderDoes::Open, tr!("Open")),
            item(FolderDoes::Rename, tr!("Rename")),
            (None, String::new(), false),
            item(FolderDoes::Ungroup, tr!("Ungroup")),
        ];
        self.show_menu(&key, &all, &place, seat);
    }

    // -- Pages ------------------------------------------------------------------------------------

    fn turn_pins(&mut self, at: At, to: usize) {
        let last = self.arranged_pins(at).0.len().saturating_sub(1);
        self.start.board_mut(at).page = to.min(last);
    }

    /// Returns whether there was another page.
    pub(super) fn step_pins(&mut self, at: At, step: isize) -> bool {
        let old = self.start.board(at).page;
        self.turn_pins(at, old.saturating_add_signed(step));
        self.start.board(at).page != old
    }

    fn scroll_pins(&mut self, at: At, props: &[Prop], now: Instant) {
        if self.start.board(at).carried().is_some() {
            return;
        }
        let board = self.start.board_mut(at);
        let step = match Scroll::of(props) {
            Scroll::Turn(by) => board.wheel.turn(by, now),
            Scroll::Move(by) => {
                board.scrolled += by.x;
                let is_far = board.scrolled.abs() >= TURNS && !board.has_turned;
                board.has_turned |= is_far;
                match board.scrolled < 0.0 {
                    _ if !is_far => 0,
                    true => 1,
                    false => -1,
                }
            }
            Scroll::End => {
                (board.scrolled, board.has_turned) = (0.0, false);
                0
            }
            Scroll::Momentum => 0,
        };
        if step != 0 {
            self.step_pins(at, step);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_stay_as_they_were() {
        let old = pages::parse("a b\nc d\ne");
        let all = pages::parse("b d a c e").concat();
        assert_eq!(pages::write(&paged_as(all, &old)), "b d a\nc\ne");
        // The first one of a page is in a folder now.
        let all = pages::parse("a F:b,c d e").concat();
        assert_eq!(pages::write(&paged_as(all, &old)), "a\nF:b,c d\ne");
        let all = pages::parse("a b d").concat();
        assert_eq!(pages::write(&paged_as(all, &old)), "a b d");
    }

    #[test]
    fn whose_views_they_are() {
        assert_eq!(At::of("pins"), Some((At::Menu, "")));
        assert_eq!(At::of("desk-dot-2"), Some((At::Desktop, "dot-2")));
        assert_eq!(At::of("desktop"), None);
    }
}

//! The menu with all apps. It begins with those that are pinned, and all others are one step away. There are several styles of it,
//! which show the same. See `ALL-APPS.md`.

mod board;
pub mod draw;
mod grid;

use byo::Prop;
use byo_kit::letters;
use byo_kit::mirror::{self, Writing};
use byo_kit::out::val;
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, has, number};

use crate::home::pages::{self, Pages, Tile};
use crate::{Does, Found, Launcher, local, text};
use board::{At, Board};

/// Our objects for the settings in the domain `launcher`
const STYLE: &str = "launcher-style";
const VIEW: &str = "launcher-view";
const PINNED: &str = "launcher-pinned";
const ON_DESKTOP: &str = "launcher-on-desktop";

/// Names, keys and what counts without them. What is pinned has no default, as that depends on which apps there are.
const SETTINGS: [(&str, &str, Option<&str>); 4] = [
    (STYLE, "style", Some("auto")),
    (VIEW, "view", Some("grid")),
    (PINNED, "pinned", None),
    (ON_DESKTOP, "on-desktop", Some("false")),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Style {
    /// A panel with icons, and kinds of apps next to them
    #[default]
    Menu,
    /// One narrow column, and menus with the apps of each kind next to it
    List,
    /// Apps at the left, folders and settings at the right
    TwoColumns,
    FullScreen,
}

impl Style {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "menu" => Self::Menu,
            "list" => Self::List,
            "two-columns" => Self::TwoColumns,
            "full-screen" => Self::FullScreen,
            _ => return None,
        })
    }
}

/// What the keyboard has got to
#[derive(Debug, Clone, Copy, PartialEq)]
enum Cursor {
    /// One of the pinned apps, or of the rows below them
    Main(usize),
    /// A row of the column next to them
    Side(usize),
}

/// All that the keyboard can get to
#[derive(Debug, Default)]
struct Stops {
    /// Pinned apps, and how many are next to each other
    tiles: usize,
    columns: usize,
    /// The views of the rows below them, and of those next to them
    rows: Vec<String>,
    side: Vec<String>,
    is_side_left: bool,
    /// Where each band of those next to them begins, if they are in some. Then all lines go from top to bottom.
    bands: Vec<usize>,
}

impl Stops {
    /// Put what is next to them in bands. `groups` are how many belong together, and `columns` how many a band has space for.
    fn in_bands(&mut self, groups: &[usize], columns: usize) {
        let mut first = 0;
        for count in groups {
            self.bands.extend((first..first + count).step_by(columns));
            first += count;
        }
    }

    /// The same for lines that go from top to bottom. `key` is as if they didn't, as for pinned apps: the next row is at the
    /// right. Those at the side are still at the side, in bands below each other.
    fn step_turned(&self, from: Option<Cursor>, key: &str) -> Option<Cursor> {
        let to_side = match self.is_side_left {
            true => "ArrowUp",
            false => "ArrowDown",
        };
        match from {
            Some(Cursor::Side(at)) => {
                let band = self.bands.iter().rposition(|b| *b <= at).unwrap_or(0);
                let first = |band: usize| self.bands.get(band).copied().unwrap_or(self.side.len());
                let column = at - first(band);
                let in_band = |to: usize| {
                    let last = first(to + 1).saturating_sub(1);
                    Some(Cursor::Side((first(to) + column).min(last)))
                };
                match key {
                    "ArrowRight" if band + 1 < self.bands.len() => in_band(band + 1),
                    "ArrowRight" => from,
                    // Above them is the field.
                    "ArrowLeft" => band.checked_sub(1).and_then(in_band),
                    "ArrowDown" if at + 1 < first(band + 1) => Some(Cursor::Side(at + 1)),
                    "ArrowUp" if at > first(band) => Some(Cursor::Side(at - 1)),
                    key if key == to_side => from,
                    _ => (self.tiles + self.rows.len() > 0)
                        .then_some(Cursor::Main(0))
                        .or(from),
                }
            }
            Some(Cursor::Main(at)) => {
                let to = match (self.step(from, key), key) {
                    // The field is above all columns, and the side isn't.
                    (_, "ArrowLeft") if at >= self.tiles || at % self.columns.max(1) == 0 => None,
                    (None, _) => from,
                    (Some(Cursor::Side(_)), _) => from,
                    (to, _) => to,
                };
                let side = (!self.side.is_empty()).then_some(Cursor::Side(0));
                if to == from && key == to_side {
                    side.or(from)
                } else {
                    to
                }
            }
            None => self.step(from, key),
        }
    }

    /// Where an arrow key leads. Nothing is the field to search in.
    fn step(&self, from: Option<Cursor>, key: &str) -> Option<Cursor> {
        let count = self.tiles + self.rows.len();
        let side = || (!self.side.is_empty()).then_some(Cursor::Side(0));
        let main = || (count > 0).then_some(Cursor::Main(0));
        let columns = self.columns.max(1);
        let is_to_side = |key: &str| (key == "ArrowLeft") == self.is_side_left;
        match (from, key) {
            (None, "ArrowDown") => main().or_else(side),
            (None, "ArrowUp") => count.checked_sub(1).map(Cursor::Main).or_else(side),
            (None, _) => None,
            (Some(Cursor::Main(at)), "ArrowDown") if at >= self.tiles => {
                Some(Cursor::Main((at + 1).min(count - 1)))
            }
            (Some(Cursor::Main(at)), "ArrowDown") => {
                let last = self.tiles - 1;
                Some(Cursor::Main(match at + columns {
                    next if next <= last => next,
                    // The last row isn't as long.
                    _ if at / columns < last / columns => last,
                    _ if self.rows.is_empty() => at,
                    _ => self.tiles,
                }))
            }
            (Some(Cursor::Main(at)), "ArrowUp") if at >= self.tiles => {
                at.checked_sub(1).map(Cursor::Main)
            }
            (Some(Cursor::Main(at)), "ArrowUp") => at.checked_sub(columns).map(Cursor::Main),
            (Some(Cursor::Main(at)), "ArrowRight")
                if at + 1 < self.tiles && (at + 1) % columns != 0 =>
            {
                Some(Cursor::Main(at + 1))
            }
            (Some(Cursor::Main(at)), "ArrowLeft") if at < self.tiles && at % columns != 0 => {
                Some(Cursor::Main(at - 1))
            }
            (Some(Cursor::Main(_)), key) if is_to_side(key) => side().or(from),
            (Some(Cursor::Main(_)), _) => from,
            (Some(Cursor::Side(at)), "ArrowDown") => Some(Cursor::Side(
                (at + 1).min(self.side.len().saturating_sub(1)),
            )),
            (Some(Cursor::Side(at)), "ArrowUp") => at.checked_sub(1).map(Cursor::Side),
            (Some(Cursor::Side(_)), key) if is_to_side(key) => from,
            (Some(Cursor::Side(_)), _) => main().or(from),
        }
    }
}

/// Something in the list of all apps
#[derive(Debug, Clone, PartialEq)]
enum Line {
    Letter(String),
    App(String),
}

/// An item of a menu next to a row. What does nothing has others in it, or is a line.
struct Entry {
    label: String,
    icon: String,
    does: Option<Does>,
    inside: Vec<Entry>,
}

impl Entry {
    fn new(label: &str, icon: &str, does: Does) -> Self {
        Self {
            label: label.to_owned(),
            icon: icon.to_owned(),
            does: Some(does),
            inside: Vec::new(),
        }
    }
}

pub struct Start {
    /// What someone has chosen, or nothing if that is up to the theme
    wanted: Option<Style>,
    pub style: Style,
    /// All apps are in a list, not next to each other.
    is_list: bool,
    /// All apps are shown, and not those that are pinned.
    pub is_all: bool,
    /// Which are pinned, or nothing if nobody has chosen that yet
    chosen: Option<Pages>,
    /// They are on the desktop, too, instead of files.
    pub on_desktop: bool,
    menu: Board,
    desktop: Board,
    /// The one where someone has pressed something last
    used: At,
    cursor: Option<Cursor>,
    /// The items of the list that are needed, and the one that was selected last
    range: (usize, usize),
    selected: usize,
    lines: Parts,
    rows: Parts,
    views: Parts,
    /// Where the row is that has opened a menu
    pub menu_from: Option<String>,
    /// The view on the desktop, as it was sent. Empty if there is none.
    sent: String,
}

impl Default for Start {
    fn default() -> Self {
        Self {
            wanted: None,
            style: Style::default(),
            is_list: false,
            is_all: false,
            chosen: None,
            on_desktop: false,
            menu: Board::default(),
            desktop: Board::default(),
            used: At::Menu,
            cursor: None,
            range: (0, 0),
            selected: 0,
            lines: Parts::default(),
            rows: Parts::default(),
            views: Parts::default(),
            menu_from: None,
            sent: String::new(),
        }
    }
}

impl Start {
    /// The props of the `setting` objects, by their IDs
    pub fn settings() -> impl Iterator<Item = (&'static str, Vec<Prop>)> {
        SETTINGS.into_iter().map(|(id, key, default)| {
            let mut props = vec![val("domain", "launcher"), val("key", key)];
            props.extend(default.map(|default| val("default", default)));
            (id, props)
        })
    }

    fn board(&self, at: At) -> &Board {
        match at {
            At::Menu => &self.menu,
            At::Desktop => &self.desktop,
        }
    }

    fn board_mut(&mut self, at: At) -> &mut Board {
        match at {
            At::Menu => &mut self.menu,
            At::Desktop => &mut self.desktop,
        }
    }

    /// The menu is opened or closed, so nothing of it is there now.
    pub fn forget_menu(&mut self) {
        self.menu = self.menu.anew();
        (self.is_all, self.cursor, self.range) = (false, None, (0, 0));
        self.lines.clear();
        self.rows.clear();
        self.views.clear();
    }

    /// In two columns, there is no space for icons next to each other.
    fn has_list(&self) -> bool {
        self.is_list || self.style == Style::TwoColumns
    }
}

/// What someone has typed, unless it is a shortcut
fn typed(props: &[Prop]) -> Option<&str> {
    let is_shortcut = ["mod-ctrl", "mod-alt", "mod-meta"]
        .iter()
        .any(|m| has(props, m));
    let text = get(props, "text").filter(|t| !t.is_empty() && !is_shortcut)?;
    (!text.chars().any(char::is_control)).then_some(text)
}

impl Launcher {
    /// Another theme can have another style, if nobody has chosen one.
    pub fn choose_style(&mut self) {
        let look = self.tree.objects_of_type("appearance").pop();
        let of_theme = look.and_then(|look| Style::parse(text(look, "launcher-look")));
        let style = self.start.wanted.or(of_theme).unwrap_or_default();
        if style != self.start.style {
            if !self.home.is_on {
                self.open(false, None);
            }
            self.start.style = style;
            self.start.menu.size = None;
        }
    }

    /// Returns whether it was handled, or nothing if it is about something else.
    pub fn start_event(&mut self, kind: &str, view: &str, props: &[Prop]) -> Option<bool> {
        let seat = get(props, "seat");
        let value = get(props, "value").unwrap_or_default();
        match (kind, view) {
            ("change", STYLE) => {
                self.start.wanted = Style::parse(value);
                self.choose_style();
                return Some(true);
            }
            ("change", VIEW) => {
                self.start.is_list = value == "list";
                return Some(true);
            }
            ("change", PINNED) => {
                self.start.chosen = (!has(props, "unset")).then(|| pages::parse(value));
                return Some(true);
            }
            ("change", ON_DESKTOP) => {
                let is_on = value == "true";
                if std::mem::replace(&mut self.start.on_desktop, is_on) != is_on {
                    self.reserve();
                }
                return Some(true);
            }
            _ if self.home.is_on => return None,
            _ => {}
        }
        if let Some(handled) = self.board_event(kind, view, props) {
            return Some(handled);
        }
        if !self.is_open {
            return None;
        }
        match (kind, view) {
            ("press", "view-grid" | "view-list") => {
                let view = &view["view-".len()..];
                self.start.is_list = view == "list";
                let props = [val("value", view)];
                self.out.batch(|em| em.message("set", VIEW, &props));
            }
            ("change", "show") => self.show_all(value == "all", seat),
            ("click", "kind-pinned") => {
                self.clear_query();
                self.show_all(false, seat);
            }
            ("click", kind) if kind.starts_with("kind-") => {
                self.show_all(true, seat);
                // Which one it is comes later.
                return None;
            }
            ("click", "row-all") if self.start.style == Style::List => {
                let all = self.all_entries();
                self.open_cascade(view, &all, props);
            }
            ("click", "row-all") => self.show_all(!self.start.is_all, seat),
            ("click", "row-places") => {
                let all = self.place_entries();
                self.open_cascade(view, &all, props);
            }
            ("range", "list") => {
                let side = |name| number(props, name).unwrap_or(0.0) as usize;
                self.start.range = (side("first"), side("last") + 1);
            }
            ("select", "list") => self.skip_letter(props),
            ("open", "list") => {
                let index = number(props, "index").map(|i| i as usize);
                let line = index.and_then(|i| self.lines().into_iter().nth(i));
                if let Some(Line::App(app)) = line {
                    self.choose(&Found::App(app), seat);
                }
            }
            // Something else than the field has the focus, but what someone types is still what they look for.
            ("keydown", "pins" | "start-all") => match typed(props) {
                Some(text) => {
                    let query = format!("{}{text}", self.query);
                    self.type_on(query, seat);
                }
                None => return Some(false),
            },
            _ => return None,
        }
        Some(true)
    }

    fn type_on(&mut self, query: String, seat: Option<&str>) {
        self.query = query;
        self.current = 0;
        self.start.cursor = None;
        self.find_files();
        let mut page = Page::new(());
        page.patch("text-field", "query", &[val("value", &*self.query)]);
        let mut end = vec![val("by", "all"), val("to", "forward")];
        end.extend(seat.map(|s| val("seat", s)));
        page.focus("query", seat.unwrap_or_default());
        page.message("move", "query", &end);
        page.send(&self.out);
    }

    pub fn clear_query(&mut self) {
        if self.query.is_empty() {
            return;
        }
        self.query.clear();
        self.find_files();
        let mut page = Page::new(());
        page.patch("text-field", "query", &[val("value", "")]);
        page.send(&self.out);
    }

    /// All apps, or only those that are pinned
    fn show_all(&mut self, is_all: bool, seat: Option<&str>) {
        if self.start.is_all == is_all {
            return;
        }
        (self.start.is_all, self.start.cursor) = (is_all, None);
        self.start.menu.folder = None;
        // What had it isn't there any more.
        self.focus_query(seat);
    }

    fn focus_query(&self, seat: Option<&str>) {
        let mut page = Page::new(());
        page.focus("query", seat.unwrap_or_default());
        page.send(&self.out);
    }

    // -- The list of all apps ---------------------------------------------------------------------

    fn lines(&self) -> Vec<Line> {
        let mut lines = Vec::new();
        for app in self.shown_apps() {
            let letter = Line::Letter(letters::letter(text(app, "name")));
            if !lines.contains(&letter) {
                lines.push(letter);
            }
            lines.push(Line::App(local(&app.id).to_owned()));
        }
        lines
    }

    /// Letters can't be opened, so the keyboard goes on to the app after or before one.
    fn skip_letter(&mut self, props: &[Prop]) {
        let Some(now) = number(props, "current").map(|i| i as usize) else {
            return;
        };
        let old = std::mem::replace(&mut self.start.selected, now);
        if !matches!(self.lines().get(now), Some(Line::Letter(_))) {
            return;
        }
        let next = if old > now && now > 0 {
            now - 1
        } else {
            now + 1
        };
        self.select_line(next);
    }

    fn select_line(&mut self, line: usize) {
        self.start.selected = line;
        let props = [val("selected", line.to_string())];
        self.out.batch(|em| em.message("select", "list", &props));
    }

    // -- Menus next to a row ----------------------------------------------------------------------

    /// All apps by their kinds
    fn all_entries(&self) -> Vec<Entry> {
        let entry = |app: &crate::Object| {
            let does = Does::Start(local(&app.id).to_owned());
            Entry::new(text(app, "name"), text(app, "icon"), does)
        };
        let mut all = Vec::new();
        let mut known: Vec<String> = Vec::new();
        for (i, (name, icon, _)) in crate::draw::KINDS.iter().enumerate().skip(1) {
            let apps = self.of_kind(i);
            if apps.is_empty() {
                continue;
            }
            known.extend(apps.iter().map(|a| a.id.clone()));
            all.push(Entry {
                label: byo_kit::tr_now!(name).to_owned(),
                icon: (*icon).to_owned(),
                does: None,
                inside: apps.into_iter().map(entry).collect(),
            });
        }
        let others = self.apps().into_iter();
        let others: Vec<Entry> = others
            .filter(|a| !known.contains(&a.id))
            .map(entry)
            .collect();
        if !others.is_empty() && !all.is_empty() {
            all.push(Entry {
                label: String::new(),
                icon: String::new(),
                does: None,
                inside: Vec::new(),
            });
        }
        all.extend(others);
        all
    }

    fn place_entries(&self) -> Vec<Entry> {
        let entry = |(i, path): (usize, &std::path::PathBuf)| {
            let icon = match i {
                0 => "fd:user-home sf:house.fill",
                _ => "fd:folder sf:folder.fill",
            };
            Entry::new(&crate::draw::file_name(path), icon, Does::OpenPlace(i))
        };
        self.places.iter().enumerate().map(entry).collect()
    }

    fn open_cascade(&mut self, row: &str, all: &[Entry], props: &[Prop]) {
        if all.is_empty() {
            return;
        }
        let of = |name| number(props, name);
        // At the right of the row (or the left in Arabic and Hebrew), unless someone has used the keyboard
        let end = if mirror::is_rtl(props) { 0.0 } else { 1.0 };
        let right = of("client-x")
            .zip(mirror::from_left(props))
            .zip(of("width"));
        let top = of("client-y").zip(of("y"));
        let mut place = match right.zip(top) {
            Some((((client_x, x), width), (client_y, y))) => vec![
                val("x", format!("{:.0}", client_x - x + width * end)),
                val("y", format!("{:.0}", client_y - y)),
            ],
            None => vec![val("at", row)],
        };
        place.extend(get(props, "seat").map(|s| val("seat", s)));
        let mut page = Page::new(());
        let mut does = Vec::new();
        page.put_with("popup", "menu", &place, |page| {
            draw::entries(all, "menu", &mut does, page);
        });
        page.send(&self.out);
        self.menu = Some((String::new(), does));
        self.start.menu_from = self.pressed.clone();
    }

    /// Whether lines go from top to bottom
    fn is_vertical(&self) -> bool {
        self.writing().is_vertical()
    }

    /// And where the next one is
    fn writing(&self) -> Writing {
        let look = self.tree.objects_of_type("appearance").pop();
        let said = look.map(|l| ["direction", "writing"].map(|name| val(name, text(l, name))));
        said.map_or_default(|s| Writing::said(&s))
    }

    // -- The keyboard -----------------------------------------------------------------------------

    /// The rows next to pinned apps, or below them, depending on the style
    fn stops(&self) -> Stops {
        let mut stops = Stops {
            tiles: self.tiles_shown(At::Menu).len(),
            columns: self.grid_of(At::Menu).columns,
            ..Stops::default()
        };
        let places = (0..self.places.len()).map(|i| format!("place-{i}"));
        let settings = self.system().map(|_| "foot-settings".to_owned());
        match self.start.style {
            Style::Menu => {
                stops.is_side_left = true;
                stops.side.push("kind-pinned".to_owned());
                let kinds = 0..crate::draw::KINDS.len();
                let kinds = kinds.filter(|i| *i == 0 || !self.of_kind(*i).is_empty());
                stops.side.extend(kinds.map(|i| format!("kind-{i}")));
                stops.side.extend(places);
            }
            Style::List if self.start.menu.folder.is_none() => {
                stops.rows = vec!["row-all".to_owned(), "row-places".to_owned()];
                stops.rows.extend(settings);
            }
            Style::TwoColumns => {
                if self.start.menu.folder.is_none() {
                    let often = self.often().into_iter();
                    let often = often.map(|a| format!("often-{}", local(&a.id)));
                    stops.rows.extend(often);
                }
                stops.rows.push("row-all".to_owned());
                stops.side.extend(places);
                stops.side.extend(settings);
            }
            Style::List | Style::FullScreen => {}
        }
        if self.is_vertical() && !stops.side.is_empty() {
            let (count, places) = (stops.side.len(), self.places.len());
            let (groups, space) = match self.start.style {
                Style::Menu => ([2, count - 2 - places, places], 176.0 - 24.0),
                _ => ([places, count - places, 0], 160.0 - 16.0),
            };
            // There is no space after the last one.
            let columns = ((space + 2.0) / crate::draw::IN_BAND) as usize;
            stops.in_bands(&groups, columns);
        }
        stops
    }

    /// The row that the keyboard has got to
    fn cursor_row(&self) -> Option<String> {
        let stops = self.stops();
        match self.start.cursor? {
            Cursor::Main(at) => stops.rows.get(at.checked_sub(stops.tiles)?).cloned(),
            Cursor::Side(at) => stops.side.get(at).cloned(),
        }
    }

    fn cursor_tile(&self) -> Option<Tile> {
        match self.start.cursor? {
            Cursor::Main(at) => self.tiles_shown(At::Menu).get(at).cloned(),
            Cursor::Side(_) => None,
        }
    }

    /// A key while nobody searches. Returns whether it was handled, or nothing if it does what it always does.
    pub fn start_key(&mut self, props: &[Prop], seat: Option<&str>) -> Option<bool> {
        if self.home.is_on || !self.query.trim().is_empty() {
            return None;
        }
        let is_all = self.start.is_all;
        let is_around = self.is_vertical() && !mirror::is_turned(props);
        let props = &*mirror::event(props);
        let mut key = get(props, "key").unwrap_or_default();
        // It is about all of the menu, which isn't turned, but the apps and rows that it goes through are.
        if is_around && self.start.cursor.is_some() {
            key = self.writing().key(key);
        }
        match key {
            "Escape" if self.start.menu.folder.is_some() => {
                self.close_pins_folder(At::Menu);
                self.start.cursor = None;
                self.focus_query(seat);
            }
            "Tab" if self.start.style == Style::FullScreen => self.show_all(!is_all, seat),
            "ArrowDown" if is_all => {
                let list = if self.start.has_list() {
                    "list"
                } else {
                    "grid"
                };
                match self.start.has_list() {
                    // The first one is a letter.
                    true => self.select_line(1),
                    false => {
                        let first = [val("selected", "0")];
                        self.out.batch(|em| em.message("select", "grid", &first));
                    }
                }
                let mut page = Page::new(());
                page.focus(list, seat.unwrap_or_default());
                page.send(&self.out);
            }
            key @ ("ArrowDown" | "ArrowUp") if !is_all => self.move_cursor(key, seat),
            key @ ("ArrowLeft" | "ArrowRight") if !is_all && self.start.cursor.is_some() => {
                self.move_cursor(key, seat);
            }
            key @ ("PageDown" | "PageUp") if !is_all => {
                self.step_pins(At::Menu, if key == "PageDown" { 1 } else { -1 });
                self.start.cursor = None;
            }
            "Enter" if self.start.cursor.is_some() => match (self.cursor_tile(), self.cursor_row())
            {
                (Some(tile), _) => {
                    self.use_pin(At::Menu, &tile, seat);
                    // Into the folder, if it is one
                    self.start.cursor = self.is_open.then_some(Cursor::Main(0));
                }
                (None, Some(row)) => {
                    let props: Vec<Prop> = seat.map(|s| val("seat", s)).into_iter().collect();
                    self.event("click", &row, &props);
                }
                (None, None) => self.start.cursor = None,
            },
            "ContextMenu" if self.start.cursor.is_some() => {
                if let Some(tile) = self.cursor_tile() {
                    let props: Vec<Prop> = seat.map(|s| val("seat", s)).into_iter().collect();
                    self.open_pin_menu(At::Menu, &tile, &props);
                }
            }
            _ => return None,
        }
        Some(true)
    }

    fn move_cursor(&mut self, key: &str, seat: Option<&str>) {
        let stops = self.stops();
        let old = self.start.cursor;
        let mut new = match stops.bands.is_empty() {
            true => stops.step(old, key),
            false => stops.step_turned(old, key),
        };
        // At the edge of a page, the next one follows, in the same row.
        let columns = stops.columns.max(1);
        if let Some(Cursor::Main(at)) = old.filter(|_| new == old)
            && self.start.style == Style::FullScreen
        {
            let row = at - at % columns;
            let is_right = key == "ArrowRight";
            if (is_right || key == "ArrowLeft")
                && self.step_pins(At::Menu, if is_right { 1 } else { -1 })
            {
                let last = self.tiles_shown(At::Menu).len().saturating_sub(1);
                let to = if is_right { row } else { row + columns - 1 };
                new = Some(Cursor::Main(to.min(last)));
            }
        }
        self.start.cursor = new;
        let seat = seat.unwrap_or_default();
        let mut page = Page::new(());
        match new {
            Some(_) if old.is_none() => page.focus("pins", seat),
            None => page.focus("query", seat),
            Some(_) => {}
        }
        let seen = match self.cursor_tile() {
            Some(tile) => Some(self.pin_view(At::Menu, &tile)),
            None => self.cursor_row(),
        };
        if let Some(seen) = seen.filter(|_| self.start.style != Style::FullScreen) {
            page.message("reveal", &seen, &[]);
        }
        page.send(&self.out);
    }

    /// Whether the screen has something else than files behind its windows
    pub fn covers_desktop(&self) -> bool {
        self.start.on_desktop && !self.home.is_on
    }
}

#[cfg(test)]
mod tests;

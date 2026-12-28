//! Which apps are on which page of the home screen, and where everything is on one. Nothing here knows about the
//! screen or anyone's apps.

use byo_kit::uri;

use crate::place::Area;

/// An icon, and the least that it needs around it with its name
pub const ICON: f64 = 60.0;
const CELL: (f64, f64) = (92.0, 96.0);
/// Above the icon
const ABOVE: f64 = 6.0;
const COLUMNS: (f64, f64) = (4.0, 8.0);
/// Next to the pages, and between them and what is above and below them
const SIDE: f64 = 12.0;
const SPACE: f64 = 8.0;
/// The dots that say which page it is
pub const DOTS: f64 = 24.0;
/// The dock with its margins
pub const DOCK: f64 = 84.0;
const DOCK_SIDE: f64 = 12.0;
const DOCK_BELOW: f64 = 24.0;
pub const IN_DOCK: usize = 4;
/// Wider than this, it would look empty.
const DOCK_WIDTH: f64 = 440.0;

/// On its side, there is less space for each. The dock is at the right then, where the home bar isn't.
const LOW_CELL: (f64, f64) = (84.0, 96.0);
const HOME_BAR: f64 = 20.0;

/// A folder has space for so many, in rows of 4, or up to 8 on a phone that is on its side.
pub const IN_FOLDER: usize = 16;
const FOLDER_SIDE: f64 = 24.0;
const FOLDER_WIDTH: f64 = 400.0;
const FOLDER_PAD: f64 = 12.0;
/// Its name, above what is in it
pub const TITLE: f64 = 56.0;

/// Something on a page
#[derive(Debug, Clone, PartialEq)]
pub enum Tile {
    App(String),
    Folder { name: String, apps: Vec<String> },
}

impl Tile {
    pub fn apps(&self) -> &[String] {
        match self {
            Self::App(app) => std::slice::from_ref(app),
            Self::Folder { apps, .. } => apps,
        }
    }

    /// Each app is only in one place, so its first one says which it is.
    pub fn key(&self) -> &str {
        self.apps().first().map_or("", String::as_str)
    }

    pub fn has(&self, app: &str) -> bool {
        self.apps().iter().any(|a| a == app)
    }

    /// Without some of its apps. Nobody needs a folder with one app.
    fn keep(self, is_kept: impl Fn(&str) -> bool) -> Option<Self> {
        let Self::Folder { name, mut apps } = self else {
            return is_kept(self.key()).then_some(self);
        };
        apps.retain(|a| is_kept(a));
        match apps.len() {
            0 => None,
            1 => apps.pop().map(Self::App),
            _ => Some(Self::Folder { name, apps }),
        }
    }
}

pub type Pages = Vec<Vec<Tile>>;

/// As it is in the settings: a line for each page, with the IDs of apps, or `Name:app,app` for a folder
pub fn parse(lines: &str) -> Pages {
    let tile = |word: &str| match word.split_once(':') {
        None => Tile::App(word.to_owned()),
        Some((name, apps)) => Tile::Folder {
            name: uri::decode(name),
            apps: apps
                .split(',')
                .filter(|a| !a.is_empty())
                .map(str::to_owned)
                .collect(),
        },
    };
    let page = |line: &str| line.split_whitespace().map(tile).collect();
    lines.lines().map(page).collect()
}

pub fn write(pages: &Pages) -> String {
    let word = |tile: &Tile| match tile {
        Tile::App(app) => app.clone(),
        Tile::Folder { name, apps } => format!("{}:{}", uri::encode_part(name), apps.join(",")),
    };
    let line = |page: &Vec<Tile>| page.iter().map(word).collect::<Vec<_>>().join(" ");
    let lines: Vec<String> = pages.iter().map(line).collect();
    lines.join("\n")
}

/// What there is to see: what was chosen, without those that aren't there, and what is new at the end. `apps` are all
/// that should be on a page. If one is too full, the rest goes to the next one.
pub fn shown(chosen: &Pages, apps: &[String], capacity: usize) -> Pages {
    let mut seen: Vec<String> = Vec::new();
    let mut pages = Pages::new();
    for page in chosen {
        let mut new = Vec::new();
        for tile in page {
            let is_there =
                |app: &str| apps.iter().any(|a| a == app) && !seen.iter().any(|s| s == app);
            if let Some(tile) = tile.clone().keep(is_there) {
                seen.extend(tile.apps().iter().cloned());
                new.push(tile);
            }
        }
        pages.push(new);
    }
    pages.retain(|p| !p.is_empty());
    for app in apps.iter().filter(|a| !seen.contains(a)) {
        match pages.last_mut() {
            Some(last) if last.len() < capacity => last.push(Tile::App(app.clone())),
            _ => pages.push(vec![Tile::App(app.clone())]),
        }
    }
    spill(&mut pages, capacity);
    if pages.is_empty() {
        pages.push(Vec::new());
    }
    pages
}

/// Move what is too much for a page to the start of the next one.
fn spill(pages: &mut Pages, capacity: usize) {
    let capacity = capacity.max(1);
    let mut at = 0;
    while at < pages.len() {
        if pages[at].len() > capacity {
            let mut rest = pages[at].split_off(capacity);
            match pages.get_mut(at + 1) {
                Some(next) => {
                    rest.append(next);
                    *next = rest;
                }
                None => pages.push(rest),
            }
        }
        at += 1;
    }
}

/// Take apps away from wherever they are. Pages stay, even empty ones, so that their numbers do.
pub fn without(pages: Pages, gone: &[String]) -> Pages {
    let is_kept = |app: &str| !gone.iter().any(|g| g == app);
    let page = |page: Vec<Tile>| page.into_iter().filter_map(|t| t.keep(is_kept)).collect();
    pages.into_iter().map(page).collect()
}

/// Put something on a page. Those after it make space.
pub fn insert(mut pages: Pages, page: usize, at: usize, tile: Tile, capacity: usize) -> Pages {
    while pages.len() <= page {
        pages.push(Vec::new());
    }
    let at = at.min(pages[page].len());
    pages[page].insert(at, tile);
    spill(&mut pages, capacity);
    pages
}

/// Put an app into the folder that begins with `key`, or make one with that and the other app. `name` is for a new one.
pub fn join(mut pages: Pages, key: &str, app: &str, name: &str) -> Pages {
    let tile = pages.iter_mut().flatten().find(|t| t.key() == key);
    match tile {
        Some(Tile::Folder { apps, .. }) => apps.push(app.to_owned()),
        Some(tile) => {
            *tile = Tile::Folder {
                name: name.to_owned(),
                apps: vec![key.to_owned(), app.to_owned()],
            };
        }
        None => pages.push(vec![Tile::App(app.to_owned())]),
    }
    pages
}

/// Have the apps of a folder where that is, as many as fit there.
pub fn ungroup(pages: Pages, key: &str, capacity: usize) -> Pages {
    let split = |tile: Tile| match tile {
        Tile::Folder { apps, .. } if apps.first().is_some_and(|a| a == key) => {
            apps.into_iter().map(Tile::App).collect()
        }
        tile => vec![tile],
    };
    let page = |page: Vec<Tile>| page.into_iter().flat_map(split).collect();
    let mut pages: Pages = pages.into_iter().map(page).collect();
    spill(&mut pages, capacity);
    pages
}

/// The page that something is on, and which one it is there
pub fn find(pages: &Pages, key: &str) -> Option<(usize, usize)> {
    let mut all = pages.iter().enumerate();
    all.find_map(|(i, page)| Some((i, page.iter().position(|t| t.key() == key)?)))
}

/// Those that people need the most on a phone, in this order
const FIRST: [&str; 23] = [
    "byo-mailbox",
    "byo-agenda",
    "byo-photos",
    "byo-camera",
    "byo-maps",
    "byo-forecast",
    "byo-notes",
    "byo-reminders",
    "byo-address-book",
    "byo-player",
    "byo-stocks",
    "byo-reader",
    "byo-calculator",
    "byo-keyring",
    "byo-explorer",
    "byo-browser",
    "byo-agents",
    "byo-audio-recorder",
    "byo-lexicon",
    "byo-translate",
    "byo-solitaire",
    "byo-minefield",
    "byo-preferences",
];

/// The kinds of those that one seldom needs
const SELDOM: [&str; 5] = [
    "System",
    "Settings",
    "Development",
    "Emulator",
    "RemoteAccess",
];

/// What there is if nobody has chosen anything. `apps` have their categories, and come in the order of their names.
pub fn usual(apps: &[(String, String)]) -> Pages {
    let place = |app: &str| FIRST.iter().position(|f| app.eq_ignore_ascii_case(f));
    let is_seldom = |categories: &str| {
        let mut all = categories.split_whitespace();
        all.any(|c| SELDOM.contains(&c))
    };
    let mut first: Vec<_> = apps.iter().filter(|(a, _)| place(a).is_some()).collect();
    first.sort_by_key(|(a, _)| place(a));
    let others = apps.iter().filter(|(a, _)| place(a).is_none());
    let (seldom, often): (Vec<_>, Vec<_>) = others.partition(|(_, c)| is_seldom(c));
    let page = |all: Vec<&(String, String)>| {
        let tile = |(app, _): &(String, String)| Tile::App(app.clone());
        all.into_iter().map(tile).collect::<Vec<_>>()
    };
    first.extend(often);
    vec![page(first), page(seldom)]
}

/// Where everything is on a screen
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub width: f64,
    pub height: f64,
    pub columns: usize,
    pub rows: usize,
    /// How much of the screen each has
    pub cell: (f64, f64),
    /// Where the first one is
    start: (f64, f64),
    /// Where the dots begin
    pub dots: f64,
    pub dock: Area,
    /// What the pages have of it: where that begins, and how wide it is
    pub pages: (f64, f64),
    /// The dock is at the right.
    is_wide: bool,
}

impl Layout {
    /// `top` is what the status bar takes.
    pub fn new((width, height): (f64, f64), top: f64) -> Self {
        let across = (width - 2.0 * SIDE).max(CELL.0);
        let columns = (across / CELL.0).floor().clamp(COLUMNS.0, COLUMNS.1);
        let dock_width = (width - 2.0 * DOCK_SIDE).clamp(0.0, DOCK_WIDTH);
        let dock_top = height - DOCK_BELOW - DOCK;
        let dots = dock_top - DOTS - SPACE / 2.0;
        let down = (dots - top - SPACE).max(CELL.1);
        let rows = (down / CELL.1).floor().max(1.0);
        // Large screens have more space between them, but not so much that nothing belongs together.
        let cell = (across / columns, (down / rows).min(CELL.1 * 1.25));
        Self {
            width,
            height,
            columns: columns as usize,
            rows: rows as usize,
            cell,
            start: ((width - cell.0 * columns) / 2.0, top + SPACE),
            dots,
            dock: [(width - dock_width) / 2.0, dock_top, dock_width, DOCK],
            pages: (0.0, width),
            is_wide: false,
        }
    }

    /// The same for a phone on its side. `left` and `right` are what a camera takes there.
    pub fn wide((width, height): (f64, f64), [left, top, right]: [f64; 3]) -> Self {
        let dock_left = width - right - DOCK_SIDE - DOCK;
        let dock_height = (height - top - 2.0 * DOCK_SIDE).clamp(0.0, DOCK_WIDTH);
        let dock_top = top + (height - top - dock_height) / 2.0;
        let from = left + SIDE;
        let across = (dock_left - SPACE - from).max(LOW_CELL.0);
        let columns = (across / LOW_CELL.0).floor().clamp(COLUMNS.0, COLUMNS.1);
        let dots = height - HOME_BAR - DOTS;
        let down = (dots - top - SPACE).max(LOW_CELL.1);
        let rows = (down / LOW_CELL.1).floor().max(1.0);
        Self {
            width,
            height,
            columns: columns as usize,
            rows: rows as usize,
            cell: (across / columns, (down / rows).min(LOW_CELL.1 * 1.25)),
            start: (from, top + SPACE),
            dots,
            dock: [dock_left, dock_top, DOCK, dock_height],
            pages: (from, across),
            is_wide: true,
        }
    }

    pub fn capacity(&self) -> usize {
        self.columns * self.rows
    }

    /// The left upper corner of a place on its page
    pub fn place(&self, at: usize) -> (f64, f64) {
        let (column, row) = (at % self.columns, at / self.columns);
        (
            self.start.0 + column as f64 * self.cell.0,
            self.start.1 + row as f64 * self.cell.1,
        )
    }

    /// The icon of a place on its page
    pub fn icon(&self, at: usize) -> Area {
        let (x, y) = self.place(at);
        icon_in((x, y), self.cell.0)
    }

    /// The place on a page that is there, or the closest one
    pub fn nearest(&self, x: f64, y: f64) -> usize {
        let part = |at: f64, start: f64, each: f64, count: usize| {
            let at = ((at - start) / each).floor().max(0.0) as usize;
            at.min(count - 1)
        };
        let column = part(x, self.start.0, self.cell.0, self.columns);
        let row = part(y, self.start.1, self.cell.1, self.rows);
        row * self.columns + column
    }

    /// The place that is right there
    pub fn hit(&self, x: f64, y: f64) -> Option<usize> {
        let at = self.nearest(x, y);
        let (left, top) = self.place(at);
        is_in([left, top, self.cell.0, self.cell.1], x, y).then_some(at)
    }

    /// One of `count` icons in the dock, on the screen
    pub fn in_dock(&self, at: usize, count: usize) -> Area {
        let [left, top, width, height] = self.dock;
        if self.is_wide {
            let each = height / IN_DOCK as f64;
            let start = top + (height - each * count as f64) / 2.0;
            let y = start + (at as f64 + 0.5) * each - ICON / 2.0;
            return [left + (width - ICON) / 2.0, y, ICON, ICON];
        }
        let each = width / IN_DOCK as f64;
        let start = left + (width - each * count as f64) / 2.0;
        let x = start + (at as f64 + 0.5) * each - ICON / 2.0;
        [x, top + (height - ICON) / 2.0, ICON, ICON]
    }

    /// How far something is from the middle of an icon in the dock, along that
    pub fn dock_way(&self, [left, top, ..]: Area, (x, y): (f64, f64)) -> f64 {
        match self.is_wide {
            true => (top + ICON / 2.0 - y).abs(),
            false => (left + ICON / 2.0 - x).abs(),
        }
    }

    /// Whether it is over the dock, or further out
    pub fn is_over_dock(&self, (x, y): (f64, f64)) -> bool {
        match self.is_wide {
            true => x >= self.dock[0],
            false => y >= self.dock[1],
        }
    }

    /// Where something would go in the dock, if that had `count`
    pub fn dock_place(&self, to: (f64, f64), count: usize) -> usize {
        let far = |at: &usize| self.dock_way(self.in_dock(*at, count), to);
        let nearest = (0..count).min_by(|a, b| far(a).total_cmp(&far(b)));
        nearest.unwrap_or(0)
    }

    /// How many apps of a folder are next to each other
    fn folder_columns(&self, count: usize) -> usize {
        if self.is_wide { count.clamp(4, 8) } else { 4 }
    }

    /// What an open folder with so many apps takes, below its name
    pub fn folder(&self, count: usize) -> Area {
        let columns = self.folder_columns(count);
        let most = FOLDER_WIDTH / 4.0 * columns as f64;
        let width = (self.width - 2.0 * FOLDER_SIDE).min(most);
        let rows = count.div_ceil(columns).max(1) as f64;
        let height = rows * CELL.1 + 2.0 * FOLDER_PAD;
        let top = ((self.height - height - TITLE) / 2.0 + TITLE).max(TITLE);
        [(self.width - width) / 2.0, top.round(), width, height]
    }

    /// Where one of these is on the screen, with its name
    pub fn in_folder(&self, at: usize, count: usize) -> Area {
        let [left, top, width, _] = self.folder(count);
        let columns = self.folder_columns(count);
        let each = (width - 2.0 * FOLDER_PAD) / columns as f64;
        [
            left + FOLDER_PAD + (at % columns) as f64 * each,
            top + FOLDER_PAD + (at / columns) as f64 * CELL.1,
            each,
            CELL.1,
        ]
    }
}

/// Where the icon is in something with a name below it
pub fn icon_in((x, y): (f64, f64), width: f64) -> Area {
    [x + (width - ICON) / 2.0, y + ABOVE, ICON, ICON]
}

pub fn is_in([left, top, width, height]: Area, x: f64, y: f64) -> bool {
    (left..left + width).contains(&x) && (top..top + height).contains(&y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(all: &str) -> Vec<String> {
        all.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn what_is_kept_of_them() {
        let lines = "a b\nMy%20apps%3A:c,d e";
        let pages = parse(lines);
        let folder = Tile::Folder {
            name: "My apps:".into(),
            apps: names("c d"),
        };
        assert_eq!(pages[1], [folder, Tile::App("e".into())]);
        assert_eq!(write(&pages), lines);
        assert_eq!(parse("a x: b")[0].len(), 3);
        // A folder without any apps is nothing.
        assert_eq!(write(&shown(&parse("a x: b"), &names("a b"), 9)), "a b");
    }

    #[test]
    fn apps_come_and_go() {
        let chosen = parse("a b c\nF:d,e,f g");
        let all = shown(&chosen, &names("a b c d e f g"), 4);
        assert_eq!(all, chosen);
        // Some aren't there now, and two are new.
        let all = shown(&chosen, &names("b d g x y"), 3);
        assert_eq!(write(&all), "b\nd g x\ny");
        // There is less space than before.
        let all = shown(&chosen, &names("a b c d e f g"), 2);
        assert_eq!(write(&all), "a b\nc F:d,e,f\ng");
        // Nothing is there twice.
        let twice = shown(&parse("a F:a,b,c\nb"), &names("a b c"), 4);
        assert_eq!(write(&twice), "a F:b,c");
        assert_eq!(shown(&Pages::new(), &[], 4), vec![Vec::<Tile>::new()]);
    }

    #[test]
    fn moving_them() {
        let pages = parse("a b\nF:c,d,e f");
        let base = without(pages.clone(), &names("d"));
        assert_eq!(write(&base), "a b\nF:c,e f");
        assert_eq!(write(&without(pages.clone(), &names("c d"))), "a b\ne f");
        // The page is full, so the last one goes on.
        let new = insert(base, 0, 1, Tile::App("d".into()), 2);
        assert_eq!(write(&new), "a d\nb F:c,e\nf");
        let new = insert(pages.clone(), 3, 7, Tile::App("x".into()), 4);
        assert_eq!(new.len(), 4);

        let new = join(pages.clone(), "a", "x", "Games");
        assert_eq!(write(&new), "Games:a,x b\nF:c,d,e f");
        let new = join(pages.clone(), "c", "x", "Games");
        assert_eq!(write(&new), "a b\nF:c,d,e,x f");
        assert_eq!(find(&new, "f"), Some((1, 1)));
        assert_eq!(write(&ungroup(pages, "c", 9)), "a b\nc d e f");
    }

    #[test]
    fn useful_ones_come_first() {
        let app = |name: &str, categories: &str| (name.to_owned(), categories.to_owned());
        let apps = [
            app("aaa", "System Utility"),
            app("byo-notes", "Office"),
            app("byo-mailbox", "Office"),
            app("game", "Game"),
        ];
        assert_eq!(write(&usual(&apps)), "byo-mailbox byo-notes game\naaa");
    }

    #[test]
    fn a_phone_has_four_columns_and_six_rows() {
        let layout = Layout::new((390.0, 844.0), 44.0);
        assert_eq!((layout.columns, layout.rows), (4, 6));
        assert_eq!(layout.capacity(), 24);
        assert_eq!(layout.place(0), (12.0, 52.0));
        let [x, y, width, height] = layout.icon(5);
        assert!(x > 103.0 && y > 148.0 && (width, height) == (60.0, 60.0));
        assert_eq!(layout.hit(x + 30.0, y + 30.0), Some(5));
        assert_eq!(layout.hit(2.0, y), None);
        assert_eq!(layout.nearest(-50.0, 5000.0), 20);
        // All of it is above the dock.
        let (_, last) = layout.place(23);
        assert!(last + layout.cell.1 <= layout.dots + 0.01);
        assert!(layout.dots + DOTS <= layout.dock[1]);
        // A small one, and one on its side
        assert_eq!(Layout::new((320.0, 568.0), 44.0).columns, 4);
        let side = Layout::new((844.0, 390.0), 44.0);
        assert_eq!((side.columns, side.rows), (8, 2));
    }

    #[test]
    fn the_dock_is_in_the_middle() {
        let layout = Layout::new((390.0, 844.0), 44.0);
        let [first, .., last] = [0, 1, 2, 3].map(|i| layout.in_dock(i, 4)[0]);
        assert!((first + ICON / 2.0 + last + ICON / 2.0 - 390.0).abs() < 0.01);
        assert_eq!(layout.in_dock(0, 1)[0] + ICON / 2.0, 195.0);
        assert_eq!(layout.dock_place((60.0, 0.0), 4), 0);
        assert_eq!(layout.dock_place((380.0, 0.0), 3), 2);
        assert!(layout.is_over_dock((0.0, 800.0)) && !layout.is_over_dock((380.0, 400.0)));
        let [_, top, _, height] = layout.folder(5);
        assert!(top >= TITLE && height > 2.0 * CELL.1);
        let [x, y, ..] = layout.in_folder(4, 5);
        assert!(x < 60.0 && y > top + CELL.1);
    }

    #[test]
    fn a_phone_on_its_side_has_the_dock_at_the_right() {
        for sides in [[44.0, 28.0, 0.0], [0.0, 28.0, 44.0], [0.0, 28.0, 0.0]] {
            let layout = Layout::wide((844.0, 390.0), sides);
            // As many as on a page if it is upright, so nothing gets to another one
            assert_eq!((layout.columns, layout.rows), (8, 3));
            assert_eq!(layout.place(0), (sides[0] + 12.0, 36.0));
            let (x, y) = layout.place(23);
            let [left, top, width, height] = layout.dock;
            assert!(x + layout.cell.0 <= left && y + layout.cell.1 <= layout.dots + 0.01);
            assert!(left + width <= 844.0 - sides[2] && top + height <= 390.0);
            let [a, b, c, d] = [0, 1, 2, 3].map(|i| layout.in_dock(i, 4)[1]);
            assert!(top < a && a + ICON < b && b < c && d + ICON < top + height);
            assert_eq!(layout.dock_place((left, 380.0), 4), 3);
            assert!(layout.is_over_dock((left, 5.0)) && !layout.is_over_dock((x, 380.0)));
            // All of a full folder can be seen.
            let [_, top, width, height] = layout.folder(IN_FOLDER);
            assert!(top >= TITLE && top + height < 390.0 && width < 844.0);
            assert_eq!(layout.in_folder(8, 16)[0], layout.in_folder(0, 16)[0]);
        }
    }
}

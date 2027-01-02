//! The files on the desktop. They aren't in a `grid-view`, as they have to fit without scrolling, can
//! be where people have put them, and fly in and out of stacks.
//!
//! Where they are is up to `layout`. Each has an object of its own that stays the same wherever it
//! goes, so the compositor can move it there with a transform. It can go somewhere else at any
//! time on the way, so stacks can be closed again while they still open.

use byo_kit::trn;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{flag_if, shorten};
use byo_kit::props::{get, has, number};

use crate::book::Book;
use crate::folder::{Entry, Folders};
use crate::groups::{self, Grouping};
use crate::layout::{Grid, Item, Layout, Point, Spot, What, arrange};
use crate::page::{Files as _, Page};
use crate::view::{Act, IN_STACK, Mode, Pane, Row, Told, View, draw_open};

/// How long files take at most to get into a stack. They are removed after that.
pub const SETTLE: Duration = Duration::from_millis(700);

/// The second click of a double click doesn't close a stack again.
const TWICE: Duration = Duration::from_millis(300);

/// How far something has to be moved until it is dragged
const FAR: f64 = 6.0;

/// How long after something was dropped files can still come from it
const LANDING: Duration = Duration::from_secs(60);

/// How far one has to scroll for the next file in a stack, with few and with many files
const STEPS: (f64, f64) = (30.0, 6.0);

/// What is so small can still be seen while it flies into a stack.
const SMALL: &str = "0.6";

const FILE_EVENTS: &str = "pointerdown, pointermove, pointerup, click, dblclick";
const STACK_EVENTS: &str =
    "pointerdown, pointermove, pointerup, click, dblclick, scroll, pointerleave";

#[derive(Default)]
pub(crate) struct Desk {
    pub(crate) book: Book,
    /// How much space there is, once that is known
    area: Point,
    has_focus: bool,
    layout: Option<Layout>,
    /// The number of the pane that these are in
    pane: u64,
    drawn: Vec<Drawn>,
    /// In the names of objects, so that they are the same for the same file
    numbers: HashMap<PathBuf, u64>,
    /// Where each file is, or the stack that it is in. The flag says that it is in one.
    homes: HashMap<PathBuf, (Point, bool)>,
    /// On the way into a stack
    leaving: HashMap<PathBuf, (Rc<Entry>, Instant)>,
    /// Some have begun to leave.
    is_restless: bool,
    /// The stack that someone looks through, which of its files is at the top, and how far they have
    /// scrolled to the next one
    scrub: Option<(PathBuf, usize, f64)>,
    pressed: Option<Pressed>,
    /// What was pressed and not dragged, so that a click is meant
    clicked: Option<PathBuf>,
    /// What was pressed when a drag began
    held: Option<PathBuf>,
    toggled: Option<Instant>,
    /// Where something was dropped that will be there soon
    landing: Option<(Point, Instant)>,
    /// Where selecting several begins, and where the keyboard is
    anchor: Option<PathBuf>,
    current: Option<PathBuf>,
}

struct Pressed {
    path: PathBuf,
    at: Point,
    /// It was selected already, maybe with others that are dragged as well.
    waits: bool,
}

/// An object that is there now
struct Drawn {
    path: PathBuf,
    number: u64,
    /// Where it is and so on, without what is in it
    props: Vec<Prop>,
    content: Drawing,
}

/// The icon of a file, or a picture of what is in it
#[derive(Clone)]
struct Picture {
    file: Rc<Entry>,
    size: u32,
}

impl PartialEq for Picture {
    /// Whether it looks the same. When a file was opened, for example, can't be seen.
    fn eq(&self, other: &Self) -> bool {
        let what = |p: &Self| (p.file.kind, p.file.time(), p.size);
        self.file.path == other.file.path && what(self) == what(other)
    }
}

#[derive(PartialEq)]
enum Drawing {
    File {
        picture: Picture,
        label: String,
        color: &'static str,
        /// Someone gives it another name.
        has_field: bool,
    },
    Stack {
        /// With their numbers. The last one is at the top.
        pictures: Vec<(u64, Picture)>,
        is_open: bool,
        size: u32,
        label: String,
        color: &'static str,
    },
}

/// Something that has a tile, as far as `Desk` has to know it
struct Thing {
    path: PathBuf,
    corner: Point,
    kind: ThingKind,
}

enum ThingKind {
    File(Rc<Entry>),
    Stack {
        name: String,
        files: Vec<Rc<Entry>>,
        is_open: bool,
    },
}

impl Desk {
    fn number_of(&mut self, path: &Path) -> u64 {
        if let Some(number) = self.numbers.get(path) {
            return *number;
        }
        let number = self.numbers.len() as u64 + 1;
        self.numbers.insert(path.to_owned(), number);
        number
    }

    fn path_of(&self, number: u64) -> Option<&PathBuf> {
        let drawn = self.drawn.iter().find(|d| d.number == number);
        drawn.map(|d| &d.path)
    }

    /// Find a place for each row. Files that are new where people have put all others stay where
    /// they get to now.
    fn place(&mut self, rows: &[Row], size: u32, is_by_hand: bool) -> Vec<Thing> {
        self.landing = self.landing.filter(|(_, since)| since.elapsed() < LANDING);
        let landing = self.landing.map(|(at, _)| Spot::of(at, self.area));
        let mut items = Vec::with_capacity(rows.len());
        let mut inside = None;
        for (i, row) in rows.iter().enumerate() {
            let of = inside
                .filter(|(stack, left)| i <= stack + left)
                .map(|(stack, _)| stack);
            if let Some(stack) = row.stack.as_ref().filter(|s| s.is_open) {
                inside = Some((i, stack.files.len()));
            }
            let spot = self.book.spot(&row.entry.name).or(landing);
            items.push(Item {
                of,
                spot: spot.filter(|_| is_by_hand),
            });
        }
        let layout = arrange(&items, self.area, size);
        let mut is_new = false;
        let mut things = Vec::new();
        for tile in &layout.tiles {
            let corner = layout.grid.corner(tile.cell);
            let (path, kind) = match &tile.what {
                What::Item(i) => {
                    let row = &rows[*i];
                    let name = &row.entry.name;
                    if is_by_hand && self.book.spot(name).is_none() {
                        let middle = layout.grid.middle(tile.cell);
                        self.book.set_spot(name, Spot::of(middle, self.area));
                        is_new = true;
                    }
                    let kind = match &row.stack {
                        Some(stack) => ThingKind::Stack {
                            name: name.clone(),
                            files: stack.files.clone(),
                            is_open: stack.is_open,
                        },
                        None => ThingKind::File(row.entry.clone()),
                    };
                    (row.entry.path.clone(), kind)
                }
                What::More(of, rest) => {
                    let files = rest.iter().flat_map(|i| match &rows[*i].stack {
                        Some(stack) => &stack.files[..],
                        None => std::slice::from_ref(&rows[*i].entry),
                    });
                    let of = of.map_or("", |i| &*rows[i].entry.name);
                    let kind = ThingKind::Stack {
                        name: String::new(),
                        files: files.cloned().collect(),
                        is_open: false,
                    };
                    (groups::path_of(&format!("\0{of}")), kind)
                }
            };
            things.push(Thing { path, corner, kind });
        }
        if is_new {
            self.book.save();
        }
        self.layout = Some(layout);
        things
    }
}

/// What someone sees if they open this: the folder with everything
fn is_more(path: &Path) -> bool {
    path.as_os_str().as_encoded_bytes().starts_with(b"\0\0")
}

fn point(props: &[Prop], x: &str, y: &str) -> Point {
    let number = |name| number(props, name).unwrap_or(0.0);
    (number(x), number(y))
}

impl View {
    pub(crate) fn is_desk(&self) -> bool {
        self.desk.is_some() && self.mode == Mode::Grid
    }

    /// The desktop remembers which files there are.
    pub(crate) fn note_files(&mut self, folders: &mut Folders) {
        let Some(desk) = &mut self.desk else {
            return;
        };
        if desk.book.folder != self.path {
            desk.book = Book::open(&self.path);
        }
        if let Some(content) = folders.get(&self.path)
            && let Ok(files) = &*content
        {
            desk.book.note(files);
        }
    }

    // -- Where files are --------------------------------------------------------

    /// Whether files are where people have put them
    pub(crate) fn is_by_hand(&self) -> bool {
        self.can_arrange() && self.desk.as_ref().is_some_and(|d| d.book.is_by_hand)
    }

    /// Whether files can be put anywhere. Stacks are always in order.
    pub(crate) fn can_arrange(&self) -> bool {
        self.is_desk() && self.grouping == Grouping::None
    }

    pub(crate) fn has_spots(&self) -> bool {
        self.desk.as_ref().is_some_and(|d| d.book.has_spots())
    }

    pub(crate) fn set_by_hand(&mut self, is_by_hand: bool) {
        if let Some(desk) = &mut self.desk
            && desk.book.is_by_hand != is_by_hand
        {
            desk.book.is_by_hand = is_by_hand;
            desk.book.save();
        }
    }

    /// Put files of the desktop somewhere else on it. The point is in the view.
    pub fn arrange_at(&mut self, paths: &[PathBuf], to: Point, page: &mut Page) {
        let Some(desk) = self.desk.as_deref_mut() else {
            return;
        };
        let (Some(layout), Some(pane)) = (&desk.layout, self.panes.first()) else {
            return;
        };
        let path = |what: &What| match what {
            What::Item(i) => pane.rows.get(*i).map(|r| &r.entry.path),
            What::More(..) => None,
        };
        let held = desk.held.take();
        let mut tiles: Vec<usize> = (0..layout.tiles.len())
            .filter(|t| path(&layout.tiles[*t].what).is_some_and(|p| paths.contains(p)))
            .collect();
        tiles.sort_by_key(|t| path(&layout.tiles[*t].what) != held.as_ref());
        let moved = layout.moved(&tiles, to);
        let was_by_hand = desk.book.is_by_hand;
        let mut set = |tile: usize, cell: usize| {
            if let What::Item(i) = layout.tiles[tile].what
                && let Some(row) = pane.rows.get(i)
            {
                let spot = Spot::of(layout.grid.middle(cell), desk.area);
                desk.book.set_spot(&row.entry.name, spot);
            }
        };
        if !was_by_hand {
            // From now on, all are where they are.
            for (i, tile) in layout.tiles.iter().enumerate() {
                set(i, tile.cell);
            }
        }
        for (tile, cell) in moved {
            set(tile, cell);
        }
        desk.book.is_by_hand = true;
        desk.book.save();
        self.show_desk(page);
    }

    /// Something was dropped there, and files will come of it.
    pub fn land_at(&mut self, at: Point) {
        if let Some(desk) = &mut self.desk {
            desk.landing = Some((at, Instant::now()));
        }
    }

    pub(crate) fn has_landed(&mut self) {
        if let Some(desk) = &mut self.desk {
            desk.landing = None;
        }
    }

    // -- How it looks -----------------------------------------------------------

    fn is_all_selected<'a>(&self, mut files: impl Iterator<Item = &'a Rc<Entry>>) -> bool {
        let selected: HashSet<&PathBuf> = self.selected.iter().collect();
        !selected.is_empty()
            && files.next().is_some_and(|f| selected.contains(&f.path))
            && files.all(|f| selected.contains(&f.path))
    }

    /// The props of a tile. They always have the same names, so that a patch covers all. If it has to go
    /// somewhere else, it waits for `delay` milliseconds.
    fn tile_props(
        &self,
        grid: &Grid,
        (x, y): Point,
        look: &str,
        is_stack: bool,
        delay: usize,
    ) -> Vec<Prop> {
        let space = match grid.is_tight {
            true => "p-1 gap-0.5",
            false if grid.icon < 48 => "py-2 px-0.5 gap-1",
            false => "p-2 gap-1",
        };
        let is_leaving = look == LEAVING;
        let class =
            format!("absolute start-0 top-0 flex-col items-center rounded-lg {space} {look}");
        let mut props = vec![
            val("class", class),
            val("width", grid.tile.0.to_string()),
            val("height", grid.tile.1.to_string()),
            val("translate-start", x.to_string()),
            val("translate-y", y.to_string()),
            val("scale", if is_leaving { SMALL } else { "1" }),
            val("events", if is_stack { STACK_EVENTS } else { FILE_EVENTS }),
            val(
                "transition",
                groups::moving(&["translate-start", "translate-y"], delay),
            ),
        ];
        flag_if(&mut props, "draggable", self.settings.is_editable);
        props
    }

    /// What there should be now, from the back to the front. The places where new ones come from are
    /// also returned.
    fn plan(&self, desk: &mut Desk, pane: &Pane) -> (Vec<Drawn>, HashMap<u64, String>) {
        if desk.area.0 <= 0.0 || desk.area.1 <= 0.0 {
            return Default::default();
        }
        let is_by_hand = self.grouping == Grouping::None && desk.book.is_by_hand;
        let things = desk.place(&pane.rows, self.size, is_by_hand);
        let Some(grid) = desk.layout.as_ref().map(|l| l.grid) else {
            return Default::default();
        };
        let mut homes = HashMap::new();
        for thing in &things {
            match &thing.kind {
                ThingKind::File(file) => {
                    homes.insert(file.path.clone(), (thing.corner, false));
                }
                ThingKind::Stack { files, .. } => {
                    let all = files.iter().map(|f| (f.path.clone(), (thing.corner, true)));
                    homes.extend(all);
                }
            }
        }
        let before = std::mem::replace(&mut desk.homes, homes);
        // Those that had a tile, and are in a stack now, fly there.
        let is_in_stack = |p: &PathBuf| desk.homes.get(p).is_some_and(|(_, is_in)| *is_in);
        desk.leaving.retain(|p, _| is_in_stack(p));
        let mut goes = Vec::new();
        for old in &desk.drawn {
            if let Drawing::File { picture, .. } = &old.content
                && is_in_stack(&old.path)
                && !desk.leaving.contains_key(&old.path)
            {
                let entry = (picture.file.clone(), Instant::now());
                desk.leaving.insert(old.path.clone(), entry);
                goes.push(&old.path);
                desk.is_restless = true;
            }
        }
        // One after the other, and the last one is the first to go back.
        let was_in = |p: &PathBuf| before.get(p).is_some_and(|(_, was_in)| *was_in);
        let comes = things.iter().filter_map(|thing| match &thing.kind {
            ThingKind::File(file) => Some(&file.path).filter(|p| was_in(p)),
            ThingKind::Stack { .. } => None,
        });
        let comes: Vec<&PathBuf> = comes.collect();
        goes.reverse();
        let mut delays: HashMap<PathBuf, usize> = HashMap::new();
        for some in [comes, goes] {
            let count = some.len();
            let some = some.into_iter().enumerate();
            delays.extend(some.map(|(i, path)| (path.clone(), groups::delay(i, count))));
        }
        let delay = |path: &Path| delays.get(path).copied().unwrap_or(0);
        let color = self.settings.color_on_desktop().unwrap_or("text-fg");
        let look = |is_selected: bool| match (is_selected, desk.has_focus) {
            (true, true) => "bg-selected",
            (true, false) => "bg-selected-inactive",
            _ => "",
        };
        // Names have two lines.
        let most = if grid.is_tight { 22 } else { 30 };
        let (mut files, mut stacks) = (Vec::new(), Vec::new());
        let mut enter = HashMap::new();
        let mut leaving: Vec<_> = desk
            .leaving
            .iter()
            .map(|(p, l)| (p.clone(), l.clone()))
            .collect();
        leaving.sort_by(|a, b| a.0.cmp(&b.0));
        let looks: Vec<&str> = things
            .iter()
            .map(|thing| match &thing.kind {
                ThingKind::File(file) if self.is_renaming(file) => "",
                ThingKind::File(file) => look(self.is_all_selected([file].into_iter())),
                ThingKind::Stack { is_open: true, .. } => "",
                ThingKind::Stack { files, .. } => look(self.is_all_selected(files.iter())),
            })
            .collect();
        for (path, (file, _)) in leaving {
            let corner = desk.homes[&path].0;
            files.push(Drawn {
                number: desk.number_of(&path),
                props: self.tile_props(&grid, corner, LEAVING, false, delay(&path)),
                content: Drawing::File {
                    picture: Picture {
                        file,
                        size: grid.icon,
                    },
                    label: String::new(),
                    color,
                    has_field: false,
                },
                path,
            });
        }
        for (thing, look) in things.into_iter().zip(looks) {
            let number = desk.number_of(&thing.path);
            match thing.kind {
                ThingKind::File(file) => {
                    // At first, they are just there.
                    if !before.is_empty() {
                        let from = match before.get(&thing.path) {
                            Some(((x, y), true)) => {
                                let there = format!("translate-start-[{x}] translate-y-[{y}]");
                                format!("{there} scale-[{SMALL}] opacity-0")
                            }
                            Some(((x, y), false)) => {
                                format!("translate-start-[{x}] translate-y-[{y}]")
                            }
                            None => format!("scale-[{SMALL}]"),
                        };
                        enter.insert(number, from);
                    }
                    files.push(Drawn {
                        number,
                        props: self.tile_props(
                            &grid,
                            thing.corner,
                            look,
                            false,
                            delay(&thing.path),
                        ),
                        content: Drawing::File {
                            label: shorten(&file.name, most),
                            color,
                            has_field: self.is_renaming(&file),
                            picture: Picture {
                                file,
                                size: grid.icon,
                            },
                        },
                        path: thing.path,
                    });
                }
                ThingKind::Stack {
                    name,
                    files: inside,
                    is_open,
                } => {
                    let scrub = desk.scrub.as_ref().filter(|(p, ..)| *p == thing.path);
                    let top = scrub.map_or(0, |(_, top, _)| (*top).min(inside.len() - 1));
                    let label = match (top, inside.len()) {
                        (0, count) if is_more(&thing.path) => {
                            // Translators: Files in a stack below the one that is shown
                            trn!("{count} more", "{count} more", count)
                        }
                        (0, count) => format!("{} ({count})", shorten(&name, most - 8)),
                        (top, _) => shorten(&inside[top].name, most),
                    };
                    let shown = inside.iter().cycle().skip(top);
                    let mut shown: Vec<_> = shown.take(inside.len().min(IN_STACK.len())).collect();
                    shown.reverse();
                    let picture = |file: &Rc<Entry>| {
                        let picture = Picture {
                            file: file.clone(),
                            size: grid.icon,
                        };
                        (desk.number_of(&file.path), picture)
                    };
                    stacks.push(Drawn {
                        number,
                        props: self.tile_props(&grid, thing.corner, look, true, 0),
                        content: Drawing::Stack {
                            pictures: match is_open {
                                true => Vec::new(),
                                false => shown.into_iter().map(picture).collect(),
                            },
                            is_open,
                            size: grid.icon,
                            label,
                            color,
                        },
                        path: thing.path,
                    });
                }
            }
        }
        // Files come out from behind their stacks.
        files.extend(stacks);
        let current = desk.current.as_ref().or_else(|| self.selected.last());
        if let Some(tile) = files.iter_mut().find(|f| Some(&f.path) == current) {
            tile.props.push(flag("focus-mark"));
        }
        (files, enter)
    }

    /// All of it, in a new object or an expansion
    pub(crate) fn draw_desk(&self, desk: &mut Desk, pane: &Pane, page: &mut Page) {
        let id = self.pane_id(pane);
        if desk.pane != pane.number {
            desk.pane = pane.number;
            desk.drawn.clear();
            desk.leaving.clear();
        }
        let (new, enter) = self.plan(desk, pane);
        let old = std::mem::take(&mut desk.drawn);
        let mut props = vec![
            val("class", "relative flex-1 min-h-0 w-full"),
            val("events", "keydown, focus, blur, pointerdown, resize"),
            flag("focusable"),
        ];
        let focus = self.settings.others.iter().any(|p| p.key() == "autofocus");
        flag_if(&mut props, "autofocus", focus && pane.number == 1);
        let outer = "relative flex-col flex-1 min-h-0 w-full";
        page.view(&format!("{id}-pane"), outer, |page| {
            page.put_with("view", &id, &props, |page| {
                for tile in &new {
                    let is_new = !old.iter().any(|o| o.number == tile.number);
                    let enter = enter.get(&tile.number).filter(|_| is_new);
                    self.draw_tile(&id, tile, enter, page);
                }
            });
            self.put_note(pane, page);
        });
        desk.drawn = new;
    }

    /// Show what is different now.
    pub(crate) fn show_desk(&mut self, page: &mut Page) {
        let Some(mut desk) = self.desk.take() else {
            return;
        };
        if let Some(pane) = self.panes.first()
            && pane.number == desk.pane
        {
            self.renew_desk(&mut desk, pane, page);
        }
        self.desk = Some(desk);
    }

    fn renew_desk(&self, desk: &mut Desk, pane: &Pane, page: &mut Page) {
        let id = self.pane_id(pane);
        let (new, enter) = self.plan(desk, pane);
        let mut old: HashMap<u64, Drawn> = std::mem::take(&mut desk.drawn)
            .into_iter()
            .map(|d| (d.number, d))
            .collect();
        let is_same = old.len() == new.len()
            && new.iter().all(|n| {
                let old = old.get(&n.number);
                old.is_some_and(|o| o.props == n.props && o.content == n.content)
            });
        if is_same {
            desk.drawn = new;
            return;
        }
        let there: HashSet<u64> = new.iter().map(|d| d.number).collect();
        let gone = old.keys().copied().filter(|n| !there.contains(n));
        let mut gone: Vec<u64> = gone.collect();
        gone.sort_unstable();
        for number in gone {
            page.remove("view", &format!("{id}-f{number}"));
            old.remove(&number);
        }
        for tile in &new {
            if let Some(old) = old.get(&tile.number) {
                remove_parts(&format!("{id}-f{}", tile.number), old, tile, page);
            }
        }
        page.patch_with("view", &id, |page| {
            for tile in &new {
                let old = old.get(&tile.number);
                match old {
                    Some(old) if old.content == tile.content => {
                        // It is mentioned in any case, for the order.
                        let props = if old.props == tile.props {
                            &[][..]
                        } else {
                            &tile.props[..]
                        };
                        page.patch("view", &format!("{id}-f{}", tile.number), props);
                    }
                    _ => {
                        let enter = enter.get(&tile.number).filter(|_| old.is_none());
                        self.draw_tile(&id, tile, enter, page);
                    }
                }
            }
        });
        desk.drawn = new;
    }

    fn draw_tile(&self, pane: &str, tile: &Drawn, enter: Option<&String>, page: &mut Page) {
        let id = format!("{pane}-f{}", tile.number);
        let part = |name: &str| format!("{id}-{name}");
        let mut props = tile.props.clone();
        props.extend(enter.map(|e| val("enter", &**e)));
        let name = |page: &mut Page, label: &str, color: &str| {
            let class = format!("text-xs text-center break-words w-full {color}");
            // Some themes have it on a plate.
            let marks = match label.chars().count() {
                0 => String::new(),
                count => format!("0-{count} skin-desktop-name-plate"),
            };
            let props = [
                val("content", label),
                val("class", class),
                val("marks", marks),
            ];
            page.put("text", &part("n"), &props);
        };
        page.put_with("view", &id, &props, |page| match &tile.content {
            Drawing::File {
                picture,
                label,
                color,
                has_field,
            } => {
                page.icon(&part("i"), &picture.file, picture.size);
                match has_field {
                    true => self.draw_field(&part("e"), "w-full", page),
                    false => name(page, label, color),
                }
            }
            Drawing::Stack {
                pictures,
                is_open,
                size,
                label,
                color,
            } => {
                let props = [
                    val("class", "relative shrink-0"),
                    val("width", size.to_string()),
                    val("height", size.to_string()),
                ];
                page.put_with("view", &part("s"), &props, |page| {
                    if *is_open {
                        draw_open(&part("o"), *size, page);
                    }
                    let places = &IN_STACK[IN_STACK.len() - pictures.len()..];
                    for ((number, picture), place) in pictures.iter().zip(places) {
                        let id = part(&format!("s{number}"));
                        let class = format!("{place} transition-transform duration-150");
                        page.view(&id, &class, |page| {
                            page.icon(&format!("{id}i"), &picture.file, picture.size);
                        });
                    }
                });
                name(page, label, color);
            }
        });
    }

    /// Files that were on the way into stacks are there.
    pub fn settle(&mut self, page: &mut Page) {
        self.land(page);
        if let Some(desk) = &mut self.desk {
            let leaving = std::mem::take(&mut desk.leaving);
            let (gone, rest): (HashMap<_, _>, HashMap<_, _>) = leaving
                .into_iter()
                .partition(|(_, (_, since))| since.elapsed() >= SETTLE);
            desk.leaving = rest;
            for old in desk.drawn.extract_if(.., |d| gone.contains_key(&d.path)) {
                page.remove(
                    "view",
                    &format!("{}-p{}-f{}", self.prefix, desk.pane, old.number),
                );
            }
        }
    }

    /// Have someone say when that is so.
    pub fn tell_desk(&mut self, told: &mut Vec<Told>) {
        let is_restless = match &mut self.desk {
            Some(desk) => std::mem::take(&mut desk.is_restless),
            None => self.is_restless(),
        };
        if is_restless {
            told.push(Told::Settle);
        }
    }

    // -- What is where ----------------------------------------------------------

    /// The row of a tile. The one for the rest has none.
    pub(crate) fn row_at(&self, number: u64) -> Option<usize> {
        let path = self.desk.as_ref()?.path_of(number)?;
        let mut rows = self.panes.first()?.rows.iter();
        rows.position(|r| r.entry.path == *path)
    }

    /// The object for a file that has a tile
    pub(crate) fn tile_id(&self, path: &Path) -> Option<String> {
        let desk = self.desk.as_ref()?;
        let tile = desk.drawn.iter().find(|d| d.path == path)?;
        let is_there = !desk.leaving.contains_key(path);
        is_there.then(|| format!("{}-p{}-f{}", self.prefix, desk.pane, tile.number))
    }

    /// The files that a tile stands for
    fn files_at(&self, path: &Path) -> Vec<PathBuf> {
        let Some(rows) = self.panes.first().map(|p| &p.rows) else {
            return Vec::new();
        };
        let paths = |rows: &mut dyn Iterator<Item = &Row>| {
            let files = rows.flat_map(Row::files).map(|f| f.path.clone());
            files.collect::<Vec<_>>()
        };
        if !is_more(path) {
            return paths(&mut rows.iter().filter(|r| r.entry.path == path));
        }
        let layout = self.desk.as_ref().and_then(|d| d.layout.as_ref());
        let mut tiles = layout.into_iter().flat_map(|l| &l.tiles);
        let rest = tiles.find_map(|t| match &t.what {
            What::More(of, rest) => {
                let of = of.map_or("", |i| rows.get(i).map_or("", |r| &*r.entry.name));
                (groups::path_of(&format!("\0{of}")) == path).then_some(rest)
            }
            What::Item(_) => None,
        });
        let rest = rest.into_iter().flatten();
        paths(&mut rest.filter_map(|i| rows.get(*i)))
    }

    /// The path of the thing that is on a tile
    fn path_on(&self, tile: usize) -> Option<PathBuf> {
        let desk = self.desk.as_ref()?;
        let rows = &self.panes.first()?.rows;
        Some(match &desk.layout.as_ref()?.tiles.get(tile)?.what {
            What::Item(i) => rows.get(*i)?.entry.path.clone(),
            What::More(of, _) => {
                let of = of.and_then(|i| rows.get(i));
                let of = of.map_or("", |r| &*r.entry.name);
                groups::path_of(&format!("\0{of}"))
            }
        })
    }

    fn tile_of(&self, path: &Path) -> Option<usize> {
        let count = self.desk.as_ref()?.layout.as_ref()?.tiles.len();
        (0..count).find(|t| self.path_on(*t).as_deref() == Some(path))
    }

    // -- What happens -----------------------------------------------------------

    fn select_files(
        &mut self,
        mut files: Vec<PathBuf>,
        folders: &mut Folders,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) {
        if !self.settings.is_multiple {
            files.truncate(1);
        }
        if files != self.selected {
            self.selected = files;
            told.push(Told::Selected);
            if self.peek.is_some() {
                self.show_peek(true, folders, page);
            }
        }
        self.show_desk(page);
    }

    /// The keyboard is at a row now.
    pub(crate) fn go_to(&mut self, row: usize, page: &mut Page) {
        let path = self.panes.first().and_then(|p| p.rows.get(row));
        let path = path.map(|r| r.entry.path.clone());
        if let Some(desk) = &mut self.desk {
            desk.anchor.clone_from(&path);
            desk.current = path;
        }
        self.show_desk(page);
    }

    /// All from where it began to there, in the order in which one sees them
    fn files_between(&self, from: &Path, to: &Path) -> Vec<PathBuf> {
        let (Some(from), Some(to)) = (self.tile_of(from), self.tile_of(to)) else {
            return self.files_at(to);
        };
        let Some(layout) = self.desk.as_ref().and_then(|d| d.layout.as_ref()) else {
            return Vec::new();
        };
        let cell = |tile: usize| layout.tiles[tile].cell;
        let (first, last) = (cell(from).min(cell(to)), cell(from).max(cell(to)));
        let mut tiles: Vec<usize> = (0..layout.tiles.len())
            .filter(|t| (first..=last).contains(&cell(*t)))
            .collect();
        tiles.sort_by_key(|t| cell(*t));
        let paths = tiles.into_iter().filter_map(|t| self.path_on(t));
        paths.flat_map(|p| self.files_at(&p)).collect()
    }

    #[expect(clippy::too_many_arguments, reason = "all are needed for some event")]
    pub(crate) fn desk_event(
        &mut self,
        kind: &str,
        tile: Option<u64>,
        props: &[Prop],
        seat: &str,
        folders: &mut Folders,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) -> bool {
        let Some(desk) = self.desk.as_deref_mut() else {
            return false;
        };
        let Some(number) = tile else {
            return match kind {
                "resize" => {
                    let area = point(props, "width", "height");
                    if area != desk.area {
                        desk.area = area;
                        self.show_desk(page);
                    }
                    true
                }
                "focus" | "blur" => {
                    desk.has_focus = kind == "focus";
                    let is_directed = desk.has_focus && has(props, "directional");
                    self.show_desk(page);
                    // Someone with a controller has to see where they are.
                    if is_directed && self.selected.is_empty() {
                        let mut home = vec![val("key", "Home")];
                        home.extend(props.iter().filter(|p| p.key() == "seat").cloned());
                        self.desk_key(&home, folders, page, told);
                    }
                    true
                }
                "keydown" => self.desk_key(props, folders, page, told),
                "pointerdown" => {
                    let extends =
                        has(props, "mod-shift") || has(props, "mod-ctrl") || has(props, "mod-meta");
                    let is_first = matches!(get(props, "button"), None | Some("0"));
                    told.extend(self.finish_renaming(true, page));
                    if is_first && !extends {
                        self.select_files(Vec::new(), folders, page, told);
                    }
                    // There may be a menu for the folder.
                    false
                }
                _ => false,
            };
        };
        let Some(path) = desk.path_of(number).cloned() else {
            return false;
        };
        match kind {
            "pointerdown" => self.press_tile(path, props, folders, page, told),
            "pointermove" => {
                let at = point(props, "client-x", "client-y");
                let is_far = |p: &Pressed| (p.at.0 - at.0).hypot(p.at.1 - at.1) >= FAR;
                if desk.pressed.as_ref().is_some_and(is_far) {
                    desk.held = desk.pressed.take().map(|p| p.path);
                    told.push(Told::Act(Act::Drag, seat.to_owned()));
                    return true;
                }
                desk.pressed.is_some()
            }
            "pointerup" => {
                let Some(pressed) = desk.pressed.take() else {
                    return false;
                };
                desk.clicked = Some(pressed.path);
                if pressed.waits {
                    let files = self.files_at(&path);
                    self.select_files(files, folders, page, told);
                }
                true
            }
            "lostpointercapture" => {
                desk.pressed = None;
                true
            }
            "click" => {
                let is_meant = desk.clicked.take().as_ref() == Some(&path);
                let has_mods = ["mod-shift", "mod-ctrl", "mod-meta", "mod-alt"];
                let is_plain = !has_mods.iter().any(|m| has(props, m));
                let is_twice = desk.toggled.is_some_and(|t| t.elapsed() < TWICE);
                if is_meant && is_plain && !is_twice && groups::is_stack(&path) {
                    self.open_tile(&path, folders, page, told);
                }
                true
            }
            "dblclick" => {
                if self.renaming.as_ref().is_some_and(|(p, _)| *p == path) {
                    return false;
                }
                if !groups::is_stack(&path) {
                    self.open_tile(&path, folders, page, told);
                }
                true
            }
            "scroll" => {
                let (x, y) = point(props, "delta-x", "delta-y");
                self.scrub(&path, if x.abs() > y.abs() { x } else { y }, page);
                true
            }
            "pointerleave" => {
                if desk.scrub.take_if(|(p, ..)| *p == path).is_some() {
                    self.show_desk(page);
                }
                true
            }
            _ => false,
        }
    }

    fn press_tile(
        &mut self,
        path: PathBuf,
        props: &[Prop],
        folders: &mut Folders,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) -> bool {
        let is_field = self.renaming.as_ref().is_some_and(|(p, _)| *p == path);
        let target = get(props, "target").unwrap_or_default();
        if is_field && target.ends_with("-e") {
            return false;
        }
        told.extend(self.finish_renaming(true, page));
        let files = self.files_at(&path);
        let is_in = !files.is_empty() && files.iter().all(|f| self.selected.contains(f));
        let is_first = matches!(get(props, "button"), None | Some("0"));
        let is_multiple = self.settings.is_multiple;
        let extends = is_first && is_multiple && has(props, "mod-shift");
        let ctrl = has(props, "mod-ctrl") || has(props, "mod-meta");
        let toggles = is_first && is_multiple && ctrl;
        let Some(desk) = self.desk.as_deref_mut() else {
            return false;
        };
        let pressed = Pressed {
            path: path.clone(),
            at: point(props, "client-x", "client-y"),
            waits: is_in && !extends && !toggles,
        };
        let waits = pressed.waits;
        desk.pressed = is_first.then_some(pressed);
        desk.clicked = None;
        desk.current = Some(path.clone());
        let anchor = desk.anchor.clone().filter(|_| extends);
        if anchor.is_none() {
            desk.anchor = Some(path.clone());
        }
        if waits {
            // It could be about all that are selected.
            return is_first;
        }
        let mut selected = self.selected.clone();
        if let Some(anchor) = anchor {
            selected = self.files_between(&anchor, &path);
        } else if toggles && is_in {
            selected.retain(|p| !files.contains(p));
        } else if toggles {
            selected.extend(files);
        } else {
            selected = files;
        }
        self.select_files(selected, folders, page, told);
        // Others may open a menu for what is selected.
        is_first
    }

    /// Someone goes through the files in a stack with two fingers, without opening it.
    fn scrub(&mut self, path: &Path, delta: f64, page: &mut Page) {
        if !groups::is_stack(path) {
            return;
        }
        let count = self.files_at(path).len();
        let Some(desk) = self.desk.as_deref_mut().filter(|_| count > 1) else {
            return;
        };
        let scrub = desk.scrub.take().filter(|(p, ..)| p == path);
        let (_, top, rest) = scrub.unwrap_or((path.to_owned(), 0, 0.0));
        let step = (400.0 / count as f64).clamp(STEPS.1, STEPS.0);
        // The content moves up if one scrolls down.
        let by = rest - delta;
        let steps = (by / step).trunc();
        let to = (top as f64 + steps).clamp(0.0, (count - 1) as f64) as usize;
        desk.scrub = Some((path.to_owned(), to, by - steps * step));
        if to != top {
            self.show_desk(page);
        }
    }

    fn open_tile(
        &mut self,
        path: &Path,
        folders: &mut Folders,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) {
        if !groups::is_stack(path) {
            return told.push(Told::Open(path.to_owned()));
        }
        let scrub = self.desk.as_ref().and_then(|d| d.scrub.as_ref());
        let top = scrub.filter(|(p, top, _)| p == path && *top > 0);
        let top = top.map(|(_, top, _)| *top);
        if let Some(file) = top.and_then(|i| self.files_at(path).into_iter().nth(i)) {
            // It is the one that they were looking for.
            return told.push(Told::Open(file));
        }
        if is_more(path) {
            // There is enough space for all of them in a window.
            return told.push(Told::Open(self.path.clone()));
        }
        if let Some(desk) = &mut self.desk {
            desk.toggled = Some(Instant::now());
        }
        if let Some(pane) = self.panes.first_mut()
            && !pane.open.remove(path)
        {
            pane.open.insert(path.to_owned());
        }
        if !std::mem::take(&mut self.selected).is_empty() {
            told.push(Told::Selected);
        }
        self.reload_all(folders, page);
    }

    pub(crate) fn desk_key(
        &mut self,
        props: &[Prop],
        folders: &mut Folders,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) -> bool {
        // It is for the field with the new name.
        if self.renaming.is_some() {
            return false;
        }
        let ctrl = has(props, "mod-ctrl") || has(props, "mod-meta");
        let shift = has(props, "mod-shift");
        let key = get(props, "key").unwrap_or_default();
        let Some(desk) = self.desk.as_deref_mut() else {
            return false;
        };
        let current = desk.current.clone();
        match key {
            "a" if ctrl && self.settings.is_multiple => {
                let rows = self.panes.first().into_iter().flat_map(|p| &p.rows);
                let all = rows.flat_map(Row::files).map(|f| f.path.clone());
                let all = all.collect();
                self.select_files(all, folders, page, told);
                return true;
            }
            _ if ctrl || has(props, "mod-alt") => return false,
            "Enter" => {
                let path = current.filter(|p| self.tile_of(p).is_some());
                let Some(path) = path.or_else(|| self.selected.first().cloned()) else {
                    return false;
                };
                self.open_tile(&path, folders, page, told);
                return true;
            }
            "ArrowLeft" | "ArrowRight" | "ArrowUp" | "ArrowDown" | "Home" | "End" => {}
            _ => return false,
        }
        let current = current.or_else(|| self.selected.last().cloned());
        let from = current.and_then(|p| self.tile_of(&p));
        let layout = self.desk.as_ref().and_then(|d| d.layout.as_ref());
        let to = match from {
            Some(from) => layout.and_then(|l| l.next(from, key)),
            None => layout.and_then(|l| l.next(0, "Home")),
        };
        let is_directed = has(props, "directional");
        let to = to.filter(|to| !is_directed || Some(*to) != from);
        let Some(path) = to.and_then(|t| self.path_on(t)) else {
            // With a controller, there is another way out of it than Tab.
            return !(is_directed && key.starts_with("Arrow"));
        };
        let Some(desk) = self.desk.as_deref_mut() else {
            return true;
        };
        desk.current = Some(path.clone());
        let anchor = desk.anchor.clone().filter(|_| shift);
        if anchor.is_none() {
            desk.anchor = Some(path.clone());
        }
        let files = match anchor.filter(|_| self.settings.is_multiple) {
            Some(anchor) => self.files_between(&anchor, &path),
            None => self.files_at(&path),
        };
        self.select_files(files, folders, page, told);
        true
    }

    /// Whether the pointer has to belong to what was pressed, also next to it
    pub fn is_tile_pressed(&self) -> bool {
        self.desk.as_ref().is_some_and(|d| d.pressed.is_some())
    }
}

/// On the way into a stack
const LEAVING: &str = "pointer-events-none";

/// Remove what was in a tile and isn't any more.
fn remove_parts(id: &str, old: &Drawn, new: &Drawn, page: &mut Page) {
    match (&old.content, &new.content) {
        (Drawing::File { has_field, .. }, Drawing::File { has_field: has, .. })
            if has_field != has =>
        {
            match has_field {
                true => page.remove("text-field", &format!("{id}-e")),
                false => page.remove("text", &format!("{id}-n")),
            }
        }
        (
            Drawing::Stack {
                pictures, is_open, ..
            },
            Drawing::Stack {
                pictures: shown,
                is_open: opens,
                ..
            },
        ) => {
            for (number, _) in pictures {
                if !shown.iter().any(|(n, _)| n == number) {
                    page.remove("view", &format!("{id}-s{number}"));
                }
            }
            if *is_open && !opens {
                page.remove("view", &format!("{id}-o"));
            }
        }
        _ => {}
    }
}

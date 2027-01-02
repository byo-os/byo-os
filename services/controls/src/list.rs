//! `list-view` and `grid-view`: any number of items that one can select, of which only those
//! near what can be seen exist as objects. See `LISTS.md`.
//!
//! The app says how many there are, and gets told with `!range` which ones to make. With `columns`,
//! a `list-view` is a table.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::io::{self, Write};
use std::time::{Duration, Instant};

use byo::Prop;
use byo::byo_write;
use byo::emitter::Emitter;
use byo_kit::mirror::{self, Writing};
use byo_kit::native::Native;
use byo_kit::opening;

use crate::aria;
use crate::expand::split_classes;
use crate::phone;
use crate::state::{expansion_prefix, number};

#[path = "letters.rs"]
mod letters;
#[path = "swipe.rs"]
mod swipe;

/// More than this many pixels, and graphics cards count them wrong.
const MAX_LENGTH: f64 = 8_000_000.0;

/// Indexes, as ranges that don't touch each other: first to last.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ranges(BTreeMap<usize, usize>);

impl Ranges {
    pub fn parse(text: &str, count: usize) -> Self {
        let mut ranges = Self::default();
        if text == "all" {
            ranges.add(0, count.wrapping_sub(1), count);
            return ranges;
        }
        for (first, last) in byo_kit::ranges::pairs(text) {
            ranges.add(first, last, count);
        }
        ranges
    }

    pub fn contains(&self, index: usize) -> bool {
        let before = self.0.range(..=index).next_back();
        before.is_some_and(|(_, last)| *last >= index)
    }

    fn add(&mut self, mut first: usize, last: usize, count: usize) {
        let Some(mut last) = count.checked_sub(1).map(|most| last.min(most)) else {
            return;
        };
        if first > last {
            return;
        }
        // Those that it touches become part of it.
        while let Some((&start, &end)) = self.0.range(..=last.saturating_add(1)).next_back() {
            if end.saturating_add(1) < first {
                break;
            }
            self.0.remove(&start);
            (first, last) = (first.min(start), last.max(end));
        }
        self.0.insert(first, last);
    }

    fn remove(&mut self, index: usize) {
        let before = self.0.range(..=index).next_back();
        let Some((start, end)) = before.map(|(s, e)| (*s, *e)).filter(|(_, e)| *e >= index) else {
            return;
        };
        self.0.remove(&start);
        if start < index {
            self.0.insert(start, index - 1);
        }
        if index < end {
            self.0.insert(index + 1, end);
        }
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Without those that there aren't any more.
    fn limit(&mut self, count: usize) {
        let old = std::mem::take(&mut self.0);
        for (first, last) in old {
            self.add(first, last, count);
        }
    }
}

impl std::fmt::Display for Ranges {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (i, (first, last)) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_char(' ')?;
            }
            match first == last {
                true => write!(f, "{first}")?,
                false => write!(f, "{first}-{last}")?,
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Selection {
    None,
    Single,
    Multiple,
}

/// One of a table
#[derive(Debug, Clone, PartialEq)]
struct Column {
    name: String,
    label: String,
    width: f64,
    /// What is in it is at the end, as numbers should be.
    is_right: bool,
}

/// How narrow a column can be
const NARROWEST: f64 = 40.0;

/// How far beyond what can be seen there are items after the app was asked, and how much of that has
/// to be left before it is asked again, as parts of what can be seen. Until new ones are there, with
/// their icons, someone who scrolls fast may have come far.
const ASKED: f64 = 1.5;
const NEEDED: f64 = 0.75;
/// The same after a jump to somewhere else, such as while someone drags the thumb. Those are there
/// sooner, and the others come next.
const FIRST: f64 = 0.25;
/// How long an app has to make what it was asked for, before it is asked for something else
const PATIENCE: Duration = Duration::from_secs(1);
/// How much longer to wait for items that an app says it has made, in milliseconds. They come later if
/// earlier ones still wait for their icons. An app may also have none.
const LATE: u32 = 500;

/// How much space there is around the items of a list without a theme: that of `p-list`, see `THEME.md`.
const USUAL_SPACE: f64 = 6.0;
/// Items that aren't higher than this are one line, and can be lower in themes with small ones.
const LINE: f64 = 28.0;
/// They still have to have an icon.
const LEAST_LINE: f64 = 18.0;
/// That on a phone at least, as in the compositor (`list-padding` in `style/theme.rs`). There, a toolbar, a field above a
/// list and its rows all begin at the same distance from the edge of the screen.
const PHONE_SPACE: f64 = 12.0;

/// How much space is around the items, in pixels. It scrolls with them.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Space {
    top: f64,
    right: f64,
    bottom: f64,
    left: f64,
}

impl Space {
    /// From classes such as `px-3` and `pt-[7px]`. `usual` is that of `p-list`. Those that depend on something else,
    /// such as `pb-safe`, aren't known here.
    fn parse(classes: &str, usual: f64) -> Self {
        let mut space = Self::default();
        for class in classes.split_whitespace() {
            let Some((name, size)) = class.split_once('-') else {
                continue;
            };
            let exact = size.strip_prefix('[').and_then(|s| s.strip_suffix("px]"));
            let size = match (exact, size) {
                (Some(size), _) => number(size),
                (None, "px") => Some(1.0),
                (None, "list") => Some(usual),
                (None, _) => number(size).map(|n| n * 4.0),
            };
            let Some(size) = size else {
                continue;
            };
            let has = |sides: &[&str]| sides.contains(&name);
            if has(&["p", "py", "pt"]) {
                space.top = size;
            }
            if has(&["p", "py", "pb"]) {
                space.bottom = size;
            }
            if has(&["p", "px", "pl", "ps"]) {
                space.left = size;
            }
            if has(&["p", "px", "pr", "pe"]) {
                space.right = size;
            }
        }
        space
    }

    /// The classes for the same space at both sides, but not above and below
    fn sides(classes: &str) -> String {
        let side = |class: &str| match class.strip_prefix("p-") {
            Some(size) => Some(format!("px-{size}")),
            None if ["px-", "pl-", "pr-", "ps-", "pe-"]
                .iter()
                .any(|p| class.starts_with(p)) =>
            {
                Some(class.to_owned())
            }
            None => None,
        };
        let sides: Vec<String> = classes.split_whitespace().filter_map(side).collect();
        sides.join(" ")
    }
}

/// Items of a list are in bands if it is this much higher than wide, and lines go from top to bottom. Otherwise, they are next to each
/// other, as high as the list, which scrolls to the side.
const HIGH: f64 = 1.2;
/// How high a band is at least, for items with one line, and for those with more. They fill the height of the list.
const BAND: f64 = 168.0;
const BAND_OF_MORE: f64 = 240.0;

/// How wide a list on a phone probably is, until that is known
const PHONE_WIDTH: f64 = 380.0;

/// How high the items of a table are at least that has its columns below each other
const FOLDED: f64 = 60.0;

struct List {
    /// Empty if it isn't a table
    columns: Vec<Column>,
    /// The column that someone makes wider: where they began, and how wide it was
    resizing: Option<(usize, f64, f64)>,
    kind: String,
    prefix: String,
    props: HashMap<String, String>,
    count: usize,
    selection: Selection,
    selected: Ranges,
    /// Where extending the selection begins, and where it goes on.
    anchor: usize,
    current: Option<usize>,
    has_focus: bool,
    /// How wide the items can be, and how high what can be seen is.
    size: (f64, f64),
    space: Space,
    /// How high a line is in the theme, if it says that
    line: Option<f64>,
    /// The scroll-view that it is in.
    view: String,
    scroll: f64,
    /// Which item was pressed, and where, while it can still be dragged. The flag says that it was
    /// selected before, maybe with others that are dragged as well.
    pressed: Option<(usize, (f64, f64), bool)>,
    /// What a finger is on, which is chosen once that is lifted, as it may only want to scroll or swipe
    touched: Option<usize>,
    /// The items that the app was last asked for.
    asked: Option<(usize, usize)>,
    /// The `!range` that the app hasn't acknowledged yet, and since when
    waits: Option<(u64, Instant)>,
    /// The app has acknowledged one before, so it is worth waiting for that.
    answers: bool,
    /// The last one is acknowledged, but the items aren't there yet.
    is_late: bool,
    letters: letters::Letters,
    /// The platform draws what is behind its rows.
    is_native: bool,
    /// The language is written from top to bottom.
    writing: Writing,
    /// Then items can be in bands that are below each other, each from top to bottom.
    has_bands: bool,
    /// What is around it isn't turned, although lines go from top to bottom elsewhere. So it stays as it is, too.
    is_kept: bool,
}

struct Item {
    list: String,
    prefix: String,
    index: usize,
    class: String,
    /// Someone changes it, so it doesn't look as if it were selected.
    is_editing: bool,
    /// How it gets to another place, if that isn't at once: the `transition` that the app wants
    moves: String,
    /// What it wants for `swipe` and `swipe-start`, if it isn't what the list says
    swipes: HashMap<&'static str, String>,
    /// What it looks like now.
    shown: Vec<Prop>,
}

#[derive(Default)]
pub struct Lists {
    lists: HashMap<String, List>,
    items: HashMap<String, Item>,
    /// Which list or item the parts of an expansion belong to.
    parts: HashMap<String, String>,
    sequences: HashMap<&'static str, u64>,
    /// How much the theme wants around the items, if it says that.
    space: Option<f64>,
    /// How high a line is there
    line: Option<f64>,
    swipes: swipe::Swipes,
    /// Whether the platform draws what is behind items
    has_native: bool,
    writing: Writing,
}

/// What the platform calls that
const ITEM: &str = "list-item";

fn flag(props: &[Prop], name: &str) -> bool {
    props
        .iter()
        .any(|p| matches!(p, Prop::Boolean { key } if key == name))
}

fn text<'a>(props: &'a [Prop], name: &str) -> &'a str {
    let value = props.iter().find_map(|p| match p {
        Prop::Value { key, value } if key == name => Some(value.as_ref()),
        _ => None,
    });
    value.unwrap_or_default()
}

fn px(name: &'static str, value: f64) -> Prop {
    Prop::val(name, format!("{}", (value * 100.0).round() / 100.0))
}

impl List {
    fn is_grid(&self) -> bool {
        self.kind == "grid-view"
    }

    fn is_on_phone(&self) -> bool {
        phone::is_on(&self.props)
    }

    fn length(&self, name: &str, default: f64) -> f64 {
        let value = self.props.get(name).and_then(|v| number(v));
        value.filter(|v| *v > 0.0).unwrap_or(default)
    }

    /// `name=Name 240`, one per line, and `right` if it is at that side.
    fn read_columns(&mut self) {
        let lines = self.props.get("columns").map_or("", String::as_str).lines();
        let new = lines.filter(|l| !l.trim().is_empty()).map(|line| {
            let (name, rest) = line.split_once('=').unwrap_or((line, line));
            let (rest, is_right) = match rest.strip_suffix(" right") {
                Some(rest) => (rest, true),
                None => (rest, false),
            };
            let sized = rest
                .rsplit_once(' ')
                .and_then(|(l, w)| Some((l, number(w)?)));
            let (label, width) = sized.unwrap_or((rest, 120.0));
            // Someone may have changed it, which counts until it is told otherwise.
            let old = self.columns.iter().find(|c| c.name == name);
            Column {
                name: name.to_owned(),
                label: label.to_owned(),
                width: old.map_or(width.max(NARROWEST), |c| c.width),
                is_right,
            }
        });
        self.columns = new.collect();
    }

    /// How wide a column is now: the first one gets narrower if there isn't enough space.
    fn width_of(&self, at: usize) -> f64 {
        let width = self.columns[at].width;
        if at > 0 || self.size.0 <= 0.0 {
            return width;
        }
        let others: f64 = self.columns[1..].iter().map(|c| c.width).sum();
        width.min((self.size.0 - others).max(100.0))
    }

    /// Whether all columns can't be next to each other on this phone. Then the first one is a line of its own, and
    /// the next two are below it, without a header.
    fn is_folded(&self) -> bool {
        if !self.is_on_phone() || self.columns.len() < 2 {
            return false;
        }
        let space = if self.size.0 > 0.0 {
            self.size.0
        } else {
            PHONE_WIDTH
        };
        self.columns.iter().map(|c| c.width).sum::<f64>() > space
    }

    fn cell_width(&self, at: usize) -> Prop {
        match (self.is_folded(), at) {
            (false, _) => px("width", self.width_of(at)),
            (true, 0) => Prop::val("width", "100%"),
            (true, _) => Prop::val("width", "auto"),
        }
    }

    /// The place for what an item has in a column, and what else it is
    fn cell(&self, at: usize, skin: &str) -> [Prop; 2] {
        let column = &self.columns[at];
        if self.is_folded() {
            let class = match at {
                0 => "h-3/5 shrink-0 flex-row items-center px-item pt-1 overflow-clip",
                1 | 2 => {
                    "h-2/5 min-w-0 flex-row items-center ps-item pb-1.5 overflow-clip opacity-70"
                }
                _ => "hidden",
            };
            return [Prop::val("class", class), self.cell_width(at)];
        }
        // The last one gets the rest.
        let grow = if at + 1 == self.columns.len() {
            "flex-1"
        } else {
            "shrink-0"
        };
        let side = if column.is_right { "justify-end" } else { "" };
        let class =
            format!("h-full flex-row items-center px-item overflow-clip {grow} {side} {skin}");
        [
            Prop::val("class", class.trim().to_owned()),
            self.cell_width(at),
        ]
    }

    fn header_look(&self) -> Prop {
        if self.is_folded() {
            return Prop::val("class", "hidden");
        }
        // It goes from edge to edge, but its columns are where those of the items are.
        let sides = Space::sides(&self.classes().1);
        let class =
            format!("relative w-full h-list-header shrink-0 flex-row skin-list-header {sides}");
        Prop::val("class", class)
    }

    fn draw_header(&self, em: &mut Emitter<impl Write>) -> io::Result<()> {
        let part = |name: String| format!("{}-{name}", self.prefix);
        let sorted = self.props.get("sort").map(String::as_str);
        let head = [self.header_look()];
        em.upsert_with("view", &part("head".into()), &head, |em| {
            for (i, column) in self.columns.iter().enumerate() {
                let mut props = self.cell(i, "skin-list-header-cell").to_vec();
                props.push(Prop::val("events", "pointerdown"));
                em.upsert_with("view", &part(format!("h{i}")), &props, |em| {
                    let is_sorted = sorted == Some(&column.name);
                    let color = if is_sorted {
                        "text-fg"
                    } else {
                        "text-fg-muted"
                    };
                    let class = format!("text-xs font-medium whitespace-nowrap {color}");
                    let label = [
                        Prop::val("content", column.label.clone()),
                        Prop::val("class", class),
                    ];
                    em.upsert("text", &part(format!("t{i}")), &label)?;
                    // Two edges of a box that is turned
                    let turn = match (is_sorted, self.props.contains_key("descending")) {
                        (false, _) => "hidden",
                        (_, true) => "rotate-45 -translate-y-[1px]",
                        _ => "-rotate-135 translate-y-[1px]",
                    };
                    let class = format!(
                        "w-[5px] h-[5px] ms-2 shrink-0 border-r-[1.5px] border-b-[1.5px] \
                         border-fg-muted {turn}"
                    );
                    em.upsert("view", &part(format!("a{i}")), &[Prop::val("class", class)])
                })?;
            }
            // The lines between them, which are easier to hit than they look
            let mut end = 0.0;
            for i in 0..self.columns.len() - 1 {
                end += self.width_of(i);
                let grip = [
                    Prop::val(
                        "class",
                        "absolute top-0 h-full w-[9px] flex-row justify-center items-center",
                    ),
                    px("start", self.space.left + end - 5.0),
                    Prop::val("cursor", "col-resize"),
                    Prop::val("events", "pointerdown, pointermove, pointerup, dblclick"),
                ];
                em.upsert_with("view", &part(format!("g{i}")), &grip, |em| {
                    let class = Prop::val("class", "w-px h-4 skin-list-header-line");
                    em.upsert("view", &part(format!("l{i}")), &[class])
                })?;
            }
            Ok(())
        })
    }

    /// Whether several items are next to each other
    fn has_cells(&self) -> bool {
        self.is_grid() || self.has_bands
    }

    fn item_height(&self) -> f64 {
        if !self.has_bands || self.is_grid() {
            return self.line_height();
        }
        let least = if self.line_height() > 36.0 {
            BAND_OF_MORE
        } else {
            BAND
        };
        let space = self.size.1 - self.space.top - self.space.bottom;
        space.max(least) / (space / least).floor().max(1.0)
    }

    fn item_width(&self) -> f64 {
        match self.is_grid() {
            true => self.length("item-width", 112.0),
            false => self.line_height(),
        }
    }

    /// Whether its items should be in bands, and it is `size` on the screen. A grid that says how high it is has all in it, as
    /// with a few pictures to choose from, so it isn't at the side of something.
    fn wants_bands(&self, size: (f64, f64)) -> bool {
        let is_whole = self.is_grid() && self.props.contains_key("height");
        self.writing.is_vertical()
            && !self.is_kept
            && !is_whole
            && self.columns.is_empty()
            && size.1 > size.0 * HIGH
    }

    /// How high an item is if lines are horizontal
    fn line_height(&self) -> f64 {
        let own = self.length("item-height", if self.is_grid() { 112.0 } else { LINE });
        let is_exact = self.props.get("exact").is_some_and(|v| v != "false");
        let own = match self.line {
            Some(line) if own <= LINE && !is_exact && !self.is_grid() => own.min(line),
            _ => own,
        };
        if self.is_folded() {
            own.max(FOLDED)
        } else {
            own
        }
    }

    /// How many are next to each other.
    fn columns(&self) -> usize {
        match self.has_cells() {
            true => (self.size.0 / self.item_width()).floor().max(1.0) as usize,
            false => 1,
        }
    }

    fn height(&self) -> f64 {
        let rows = self.count.div_ceil(self.columns());
        (rows as f64 * self.item_height()).min(MAX_LENGTH)
    }

    /// The classes for what is around it, and those for what is scrolled, such as paddings
    fn classes(&self) -> (String, String) {
        let class = self.props.get("class").map_or("", String::as_str);
        let (around, inside) = split_classes(class);
        // What is selected doesn't touch the edges.
        let space = if self.is_grid() { "" } else { "p-list " };
        (around, format!("{space}{inside}"))
    }

    /// What its items are to the compositor
    pub fn row(&self) -> &'static str {
        if self.is_native { "native" } else { "view" }
    }

    /// Bands scroll down, and everything else goes to the side if lines go from top to bottom.
    fn flow(&self) -> &'static str {
        if self.has_bands && self.writing == Writing::VerticalRl {
            // The first line of a band is at the right.
            "flow-normal dir-rtl"
        } else if self.has_bands {
            "flow-normal"
        } else {
            "flow-auto"
        }
    }

    fn scroll_look(&self) -> Prop {
        let (flow, inside) = (self.flow(), self.classes().1);
        Prop::val("class", format!("{flow} flex-1 min-h-0 {inside}"))
    }

    fn root_look(&self) -> Prop {
        let around = self.classes().0;
        // The letters are next to the items and their scroll bar.
        let space = if self.letters.shown.is_empty() {
            ""
        } else {
            letters::SPACE
        };
        let flow = self.flow();
        let class =
            format!("relative flex flex-col overflow-clip {flow} skin-list {around} {space}");
        Prop::val("class", class.trim_end().to_owned())
    }

    /// Returns whether there is another space around the items now.
    fn set_space(&mut self, usual: f64) -> bool {
        let new = Space::parse(&self.classes().1, usual);
        let old = std::mem::replace(&mut self.space, new);
        if self.size.0 > 0.0 {
            // What they are in is as wide as before.
            let more = old.left + old.right - new.left - new.right;
            self.size.0 = (self.size.0 + more).max(0.0);
        }
        old != new
    }

    /// `space` is that of `p-list`.
    fn update(&mut self, props: HashMap<String, String>, space: f64) {
        let before = self.props.get("selected").cloned();
        self.props = props;
        self.set_space(space);
        self.count = self.length("count", 0.0) as usize;
        if !self.is_grid() {
            self.read_columns();
        }
        self.read_letters();
        self.selection = match self.props.get("selection").map(String::as_str) {
            Some("none") => Selection::None,
            Some("multiple") => Selection::Multiple,
            _ => Selection::Single,
        };
        // The app only decides about it when it says something new.
        let selected = self.props.get("selected").cloned();
        if selected != before
            && let Some(selected) = selected
        {
            self.select(&selected);
        }
        self.selected.limit(self.count);
        self.current = self.current.filter(|c| *c < self.count);
        if self.anchor >= self.count {
            self.anchor = self.current.unwrap_or(0);
        }
    }

    fn select(&mut self, selected: &str) {
        let new = Ranges::parse(selected, self.count);
        // Many apps only repeat what they were told, and where it began still matters then.
        if new == self.selected && self.current.is_some() {
            return;
        }
        self.selected = new;
        self.current = self.selected.0.values().next_back().copied();
        self.anchor = self.selected.0.keys().next().copied().unwrap_or(0);
    }

    /// What `item` looks like and where it is.
    fn item_props(&self, item: &Item) -> Vec<Prop> {
        let columns = self.columns();
        let look = match (
            self.selected.contains(item.index) && !item.is_editing,
            self.has_focus,
        ) {
            (true, true) => "skin-list-selected",
            (true, false) => "skin-list-selected-inactive",
            _ => "",
        };
        let mut props = Vec::new();
        let (row, column) = (item.index / columns, item.index % columns);
        let corners = if self.is_grid() {
            "skin-grid-item"
        } else if self.is_folded() {
            "w-full flex-row flex-wrap skin-list-item"
        } else if !self.columns.is_empty() {
            "w-full flex-row skin-list-item"
        } else {
            "w-full skin-list-item"
        };
        // Themes can have something else for icons than for rows.
        let icon = match self.is_grid() && !look.is_empty() {
            true => "skin-grid-selected",
            false => "",
        };
        let is_marked = !look.is_empty();
        let (corners, look) = match self.is_native {
            // The platform draws what is behind it.
            true => {
                let inside = if is_marked {
                    "skin-list-selected-inside"
                } else {
                    ""
                };
                (corners.trim_end_matches("skin-list-item"), inside)
            }
            false => (corners, look),
        };
        let class = format!(
            "absolute overflow-hidden flow-auto {corners} {look} {icon} {}",
            item.class
        );
        if self.is_native {
            props.push(Prop::val("widget", ITEM));
            props.extend(is_marked.then(|| Prop::flag("selected")));
            props.extend((is_marked && self.has_focus).then(|| Prop::flag("focused")));
        }
        props.push(Prop::val("class", class.trim().to_owned()));
        let is_selected = self.selected.contains(item.index);
        props.push(aria::role("option"));
        props.push(aria::state("aria-selected", is_selected));
        if self.has_bands && !self.is_grid() {
            let width = (self.size.0 / columns as f64).max(self.item_width());
            props.push(px("start", column as f64 * width));
            props.push(px("width", width));
        } else if self.is_grid() {
            // What is left over goes between them.
            let width = self.item_width();
            let space = (self.size.0 / columns as f64).max(width);
            props.push(px("start", column as f64 * space + (space - width) / 2.0));
            props.push(px("width", width));
        } else {
            props.push(px("start", 0.0));
        }
        props.push(px("top", row as f64 * self.item_height()));
        props.push(px("height", self.item_height()));
        if !item.moves.is_empty() {
            props.push(Prop::val("transition", item.moves.clone()));
        }
        if item.index >= self.count {
            props.push(Prop::flag("hidden"));
        }
        props
    }

    /// Where a new item comes from, if it comes out of another one: how `enter` says it
    fn way_from(&self, from: usize, to: usize) -> String {
        let columns = self.columns();
        let width = match self.has_cells() {
            true => (self.size.0 / columns as f64).max(self.item_width()),
            false => 0.0,
        };
        let far = |from: usize, to: usize, size: f64| ((from as f64 - to as f64) * size).round();
        let x = far(from % columns, to % columns, width);
        let y = far(from / columns, to / columns, self.item_height());
        format!("translate-start-[{x}px] translate-y-[{y}px] scale-[0.6] opacity-0")
    }

    /// The first and the last item that are at most `margin` away from what can be seen.
    fn near(&self, margin: f64) -> Option<(usize, usize)> {
        let last = self.count.checked_sub(1)?;
        let row = |y: f64| (y.max(0.0) / self.item_height()) as usize;
        let columns = self.columns();
        // Nobody says where it is right after it got shorter.
        let most = (self.whole_height() - self.size.1).max(0.0);
        let scroll = self.scroll.min(most) - self.space.top;
        let first = row(scroll - margin) * columns;
        let end = (row(scroll + self.size.1 + margin) + 1).saturating_mul(columns) - 1;
        Some((first.min(last), end.min(last)))
    }

    /// Where to scroll for an item to be seen, if it can't be now.
    fn scroll_for(&self, index: usize) -> Option<f64> {
        let height = self.item_height();
        // With the space around it, so that one gets to both ends.
        let top = (index / self.columns()) as f64 * height;
        let end = top + self.space.top + height + self.space.bottom;
        let to = if top < self.scroll {
            top
        } else if end > self.scroll + self.size.1 {
            (end - self.size.1).max(0.0)
        } else {
            return None;
        };
        (self.size.1 > 0.0).then_some(to)
    }

    /// Where a key goes to. `None` if it isn't one of ours.
    fn target_of(&self, key: &str) -> Option<usize> {
        let last = self.count.checked_sub(1)?;
        let Some(at) = self.current else {
            return match key {
                "ArrowDown" | "Home" => Some(0),
                "ArrowUp" | "End" => Some(last),
                "ArrowRight" | "ArrowLeft" if self.has_cells() => Some(0),
                _ => None,
            };
        };
        let columns = self.columns();
        let high = self.size.1 - self.space.top - self.space.bottom;
        let page = (high / self.item_height()).floor().max(1.0) as usize * columns;
        Some(match key {
            "ArrowUp" => at.checked_sub(columns).unwrap_or(at),
            "ArrowDown" if at + columns <= last => at + columns,
            // From the row before the last, which isn't full
            "ArrowDown" if at / columns < last / columns => last,
            "ArrowDown" => at,
            "ArrowLeft" if self.has_cells() => at.saturating_sub(1),
            "ArrowRight" if self.has_cells() => (at + 1).min(last),
            "Home" => 0,
            "End" => last,
            "PageUp" => at.checked_sub(page).unwrap_or(at % columns),
            "PageDown" => (at + page).min(last),
            _ => return None,
        })
    }

    /// Returns whether that changed anything.
    fn choose(&mut self, index: usize, extend: bool, toggle: bool) -> bool {
        let before = (self.selected.clone(), self.current);
        match self.selection {
            Selection::None => {}
            Selection::Multiple if extend => {
                let (a, b) = (self.anchor.min(index), self.anchor.max(index));
                if !toggle {
                    self.selected = Ranges::default();
                }
                self.selected.add(a, b, self.count);
            }
            _ if toggle && self.selected.contains(index) => {
                self.selected.remove(index);
                self.anchor = index;
            }
            _ => {
                if !toggle || self.selection == Selection::Single {
                    self.selected = Ranges::default();
                }
                self.selected.add(index, index, self.count);
                self.anchor = index;
            }
        }
        self.current = Some(index);
        before != (self.selected.clone(), self.current)
    }

    /// Returns whether that is something new.
    fn select_all(&mut self) -> bool {
        let all = Ranges::parse("all", self.count);
        std::mem::replace(&mut self.selected, all) != self.selected
    }
}

/// How far one has to move something that is pressed until it is dragged.
const FAR: f64 = 6.0;

/// Where on the screen an event was, as how far it is from where lines begin, and from the first one. Only the distance between two
/// of them means something.
fn along(props: &[Prop]) -> (f64, f64) {
    let across = mirror::across(props).unwrap_or(0.0);
    (across, mirror::down(props).unwrap_or(0.0))
}

type Out<'a> = &'a mut dyn Write;

impl Lists {
    /// Others may draw what is behind items from now on. Returns whether there are no lists yet.
    pub fn set_native(&mut self, native: &Native) -> bool {
        self.has_native = native.has(ITEM);
        for list in self.lists.values_mut() {
            list.is_native = self.has_native && !list.is_grid();
        }
        self.lists.is_empty() && self.items.is_empty()
    }

    pub fn is_ours(kind: &str) -> bool {
        matches!(kind, "list-view" | "grid-view" | "list-item")
    }

    /// The list or item that an object of an expansion belongs to.
    pub fn owner_of(&self, part: &str) -> Option<String> {
        self.parts.get(local(part)).cloned()
    }

    /// Whether the list of an item has to know where the pointer goes.
    pub fn is_pressed(&self, item: &str) -> bool {
        let list = self.items.get(item).and_then(|i| self.lists.get(&i.list));
        list.is_some_and(|l| l.pressed.is_some())
    }

    /// A list with the focus says what the standard menus can do with it, see `DESKTOP.md`.
    fn tell_actions(&self, out: Out, id: &str, props: &[Prop]) -> io::Result<()> {
        let list = &self.lists[id];
        let actions = format!("{}-actions", list.prefix);
        if list.selection != Selection::Multiple {
            return Ok(());
        }
        if !list.has_focus {
            return Emitter::new(out).frame(|em| em.destroy("app-actions", &actions));
        }
        let mut all = vec![
            Prop::val("for", id.to_owned()),
            Prop::val("names", "select-all"),
            Prop::val("seat", text(props, "seat").to_owned()),
        ];
        all.extend(flag(props, "over").then(|| Prop::flag("over")));
        Emitter::new(out).frame(|em| em.upsert("app-actions", &actions, &all))
    }

    fn event(&mut self, out: Out, kind: &'static str, id: &str, props: &[Prop]) -> io::Result<()> {
        let next = self.sequences.entry(kind).or_default();
        let seq = *next;
        *next += 1;
        Emitter::new(out).frame(|em| em.event(kind, seq, id, props))
    }

    /// Answer `?expand`.
    pub fn expand(
        &mut self,
        out: Out,
        seq: u64,
        id: &str,
        mut props: HashMap<String, String>,
    ) -> io::Result<()> {
        let kind = props.remove("kind").unwrap_or_default();
        let prefix = expansion_prefix(id);
        if kind == "list-item" {
            let list = props.remove("in").unwrap_or_default();
            let index = props.get("index").and_then(|i| i.parse().ok());
            let mut item = Item {
                list,
                prefix: prefix.clone(),
                index: index.unwrap_or(0),
                is_editing: props.contains_key("editing"),
                moves: props.remove("moves").unwrap_or_default(),
                class: props.remove("class").unwrap_or_default(),
                swipes: ["swipe", "swipe-start"]
                    .into_iter()
                    .filter_map(|name| Some((name, props.remove(name)?)))
                    .collect(),
                shown: Vec::new(),
            };
            if let Some(list) = self.lists.get(&item.list) {
                item.shown = list.item_props(&item);
            } else {
                tracing::warn!("{id} is a list-item that isn't in a list");
            }
            let mut shown = item.shown.clone();
            let list = self.lists.get(&item.list);
            let from = props.get("from").and_then(|f| f.parse().ok());
            if let (Some(from), Some(list)) = (from, list) {
                shown.push(Prop::val("enter", list.way_from(from, item.index)));
            }
            let is_draggable = list.is_some_and(|l| l.props.contains_key("draggable"));
            shown.extend(is_draggable.then(|| Prop::flag("draggable")));
            self.parts.insert(format!("{prefix}-root"), id.to_owned());
            let index = item.index;
            let of = item.list.clone();
            self.items.insert(id.to_owned(), item);
            shown.push(self.item_events(id, is_draggable));
            match self.swiped(id, index) {
                Some(at) => shown.push(at),
                None if self.swipes.is_about(id) => self.forget(&mut *out)?,
                None => {}
            }
            let list = self.lists.get(&of);
            let row = list.map_or("view", List::row);
            Emitter::new(&mut *out).frame(|em| {
                em.expanded_with(seq, |em| {
                    em.upsert_with(row, &format!("{prefix}-root"), &shown, |em| {
                        for (i, column, list) in list
                            .into_iter()
                            .flat_map(|l| l.columns.iter().enumerate().map(move |(i, c)| (i, c, l)))
                        {
                            let cell = list.cell(i, "");
                            em.upsert_with("view", &format!("{prefix}-c{i}"), &cell, |em| {
                                em.slot_push(&column.name)?;
                                em.pop()
                            })?;
                        }
                        em.slot_push("_")?;
                        em.pop()
                    })
                })
            })?;
            let asked = list.filter(|l| l.is_late).and_then(|l| l.asked);
            let is_end = asked.is_some_and(|(first, last)| index == first || index == last);
            if is_end && self.has_asked(&of) {
                self.go_on(out, &of)?;
            }
            return Ok(());
        }

        let is_on_phone = phone::is_on(&props);
        let old = self.lists.get(id);
        let is_moved = old.is_some_and(|l| l.is_on_phone() != is_on_phone);
        let space = self.usual_space(is_on_phone);
        let list = self.lists.entry(id.to_owned()).or_insert_with(|| List {
            columns: Vec::new(),
            resizing: None,
            kind: kind.clone(),
            prefix: prefix.clone(),
            props: HashMap::new(),
            count: 0,
            selection: Selection::Single,
            selected: Ranges::default(),
            anchor: 0,
            current: None,
            has_focus: false,
            size: (0.0, 0.0),
            space: Space::default(),
            line: self.line,
            view: String::new(),
            scroll: 0.0,
            asked: None,
            waits: None,
            answers: false,
            is_late: false,
            letters: letters::Letters::default(),
            is_native: false,
            writing: Writing::Horizontal,
            has_bands: false,
            is_kept: false,
            pressed: None,
            touched: None,
        });
        list.writing = self.writing;
        list.kind = kind;
        list.is_native = self.has_native && !list.is_grid();
        list.update(props, space);
        list.letters.shown = list.wanted_letters();
        for part in ["root", "scroll", "content", "actions", "strip"] {
            let part = format!("{prefix}-{part}");
            self.parts.insert(part, id.to_owned());
        }
        for i in 0..list.columns.len() {
            self.parts.insert(format!("{prefix}-h{i}"), id.to_owned());
            self.parts.insert(format!("{prefix}-g{i}"), id.to_owned());
        }
        let mut root = vec![
            list.root_look(),
            Prop::val("events", "keydown, focus, blur, pointerdown"),
            Prop::flag("focusable"),
            aria::role("listbox"),
        ];
        for name in ["width", "height", "autofocus", "aria-label"] {
            if let Some(value) = list.props.get(name) {
                root.push(match value.is_empty() {
                    true => Prop::flag(name),
                    false => Prop::val(name, value.clone()),
                });
            }
        }
        let content = [
            Prop::val("class", "relative w-full mb-safe"),
            px("height", list.height()),
        ];
        Emitter::new(&mut *out).frame(|em| {
            em.expanded_with(seq, |em| {
                em.upsert_with("view", &format!("{prefix}-root"), &root, |em| {
                    if !list.columns.is_empty() {
                        list.draw_header(em)?;
                    }
                    // It tells this daemon anyway, without events to itself.
                    let mut class = vec![list.scroll_look(), Prop::val("events", "none")];
                    let is_set = |n: &&str| list.props.get(*n).is_some_and(|v| v != "false");
                    let pulls = ["refreshes", "refreshing"].into_iter().filter(is_set);
                    class.extend(pulls.map(Prop::flag));
                    em.upsert_with("scroll-view", &format!("{prefix}-scroll"), &class, |em| {
                        em.upsert_with("view", &format!("{prefix}-content"), &content, |em| {
                            em.slot_push("_")?;
                            em.pop()
                        })
                    })?;
                    list.draw_letters(em)
                })
            })
        })?;
        if is_moved {
            self.show_items(&mut *out, id)?;
        }
        self.refresh(out, id)
    }

    /// Show what has changed, and ask for items that will be needed soon.
    fn refresh(&mut self, out: Out, id: &str) -> io::Result<()> {
        self.show_letters(&mut *out, id)?;
        let Some(list) = self.lists.get_mut(id) else {
            return Ok(());
        };
        let mut changed = Vec::new();
        let row = list.row();
        for item in self.items.values_mut().filter(|i| i.list == id) {
            let props = list.item_props(item);
            if props != item.shown {
                // Such as `selected`, if it isn't any more
                let is_gone = |old: &&Prop| props.iter().all(|new| new.key() != old.key());
                let gone = item.shown.iter().filter(is_gone);
                let gone = gone.map(|old| Prop::remove(old.key().to_owned()));
                let all: Vec<Prop> = props.iter().cloned().chain(gone).collect();
                changed.push((format!("{}-root", item.prefix), all));
                item.shown = props;
            }
        }
        if !changed.is_empty() {
            Emitter::new(&mut *out).frame(|em| {
                changed
                    .iter()
                    .try_for_each(|(part, props)| em.patch(row, part, props))
            })?;
        }
        self.ask(out, id)
    }

    /// Ask for items that will be needed soon. The app gets one `!range` after the other, or it would
    /// make items for all places that someone has only scrolled past.
    fn ask(&mut self, out: Out, id: &str) -> io::Result<()> {
        let Some(list) = self.lists.get_mut(id) else {
            return Ok(());
        };
        let is_busy = list.waits.is_some_and(|w| w.1.elapsed() < PATIENCE);
        if list.size.1 <= 0.0 || (list.answers && is_busy) {
            return Ok(());
        }
        let needed = list.near(list.size.1 * NEEDED);
        let is_there = match (needed, list.asked) {
            (Some(needed), Some(asked)) => asked.0 <= needed.0 && needed.1 <= asked.1,
            (None, None) => true,
            _ => false,
        };
        if is_there {
            return Ok(());
        }
        let is_far = match (list.near(0.0), list.asked) {
            (Some(seen), Some(asked)) => seen.1 < asked.0 || asked.1 < seen.0,
            _ => false,
        };
        // Without an answer, nothing would ask for the rest.
        let margin = if is_far && list.answers { FIRST } else { ASKED };
        list.asked = list.near(list.size.1 * margin);
        let Some((first, last)) = list.asked else {
            return Ok(());
        };
        let seq = self.sequences.get("range").copied().unwrap_or(0);
        list.waits = Some((seq, Instant::now()));
        list.is_late = false;
        let props = [
            Prop::val("first", first.to_string()),
            Prop::val("last", last.to_string()),
        ];
        self.event(out, "range", id, &props)
    }

    /// An app has acknowledged a `!range`.
    pub fn answered(&mut self, out: Out, seq: u64) -> io::Result<()> {
        let waits = |l: &List| l.waits.is_some_and(|w| w.0 == seq);
        let Some((id, list)) = self.lists.iter_mut().find(|(_, l)| waits(l)) else {
            return Ok(());
        };
        list.answers = true;
        let id = id.clone();
        list.is_late = true;
        let timer = format!("{}-late", list.prefix);
        if self.has_asked(&id) {
            return self.go_on(out, &id);
        }
        Emitter::new(out)
            .frame(|em| byo_write!(em, +timer {timer.as_str()} delay={LATE.to_string()}))
    }

    /// Whether the first and the last item that an app was asked for are there.
    fn has_asked(&self, id: &str) -> bool {
        let Some((first, last)) = self.lists.get(id).and_then(|l| l.asked) else {
            return true;
        };
        let has = |index| {
            self.items
                .values()
                .any(|i| i.index == index && i.list == id)
        };
        has(first) && has(last)
    }

    /// All that the app was asked for is there. By now, other items may be needed.
    fn go_on(&mut self, out: Out, id: &str) -> io::Result<()> {
        if let Some(list) = self.lists.get_mut(id) {
            list.waits = None;
            list.is_late = false;
        }
        self.ask(out, id)
    }

    /// The items of the list with this prefix don't seem to come.
    pub fn on_late(&mut self, out: Out, prefix: &str) -> io::Result<()> {
        let is_it = |l: &List| l.is_late && l.prefix == prefix;
        let Some((id, _)) = self.lists.iter().find(|(_, l)| is_it(l)) else {
            return Ok(());
        };
        let id = id.clone();
        self.go_on(out, &id)
    }

    /// The theme wants another space around items. The compositor knows that by itself, except for where what is
    /// `absolute` has to be.
    pub fn set_space(&mut self, out: Out, space: Option<f64>) -> io::Result<()> {
        if self.space == space {
            return Ok(());
        }
        self.space = space;
        self.show_space(out)
    }

    /// What `p-list` is, on a phone or not
    fn usual_space(&self, is_on_phone: bool) -> f64 {
        let space = self.space.unwrap_or(USUAL_SPACE);
        match is_on_phone {
            true => space.max(PHONE_SPACE),
            false => space,
        }
    }

    fn show_space(&mut self, out: Out) -> io::Result<()> {
        let usual = [false, true].map(|is_on_phone| self.usual_space(is_on_phone));
        let changed = self.lists.iter_mut();
        let changed = changed.filter_map(|(id, l)| {
            let usual = usual[usize::from(l.is_on_phone())];
            l.set_space(usual).then(|| id.clone())
        });
        for id in changed.collect::<Vec<_>>() {
            let list = &self.lists[&id];
            if list.is_folded() {
                self.show_cells(&mut *out, &id)?;
            } else if !list.columns.is_empty() {
                self.show_widths(&mut *out, &id, 0)?;
            }
            self.refresh(&mut *out, &id)?;
        }
        Ok(())
    }

    /// The theme has lines of another height.
    pub fn set_line(&mut self, out: Out, line: Option<f64>) -> io::Result<()> {
        let line = line.map(|line| line.max(LEAST_LINE));
        if self.line == line {
            return Ok(());
        }
        self.line = line;
        let mut changed = Vec::new();
        for (id, list) in &mut self.lists {
            let old = (list.line_height(), list.item_height());
            list.line = line;
            if (list.line_height(), list.item_height()) != old {
                let part = format!("{}-content", list.prefix);
                changed.push((id.clone(), part, px("height", list.height())));
            }
        }
        for (id, part, height) in changed {
            Emitter::new(&mut *out).frame(|em| em.patch("view", &part, &[height]))?;
            self.refresh(&mut *out, &id)?;
        }
        Ok(())
    }

    /// The language is written from top to bottom now, or isn't any more.
    pub fn set_writing(&mut self, out: Out, writing: Writing) -> io::Result<()> {
        if self.writing == writing {
            return Ok(());
        }
        self.writing = writing;
        let mut all = Vec::new();
        for (id, list) in &mut self.lists {
            list.writing = writing;
            list.has_bands = false;
            all.push(id.clone());
        }
        all.iter().try_for_each(|id| self.turn(&mut *out, id))
    }

    /// The items of a list are in bands now, or in a row.
    fn turn(&mut self, out: Out, id: &str) -> io::Result<()> {
        let Some(list) = self.lists.get(id) else {
            return Ok(());
        };
        let part = |name: &str| format!("{}-{name}", list.prefix);
        Emitter::new(&mut *out).frame(|em| {
            em.patch("view", &part("root"), &[list.root_look()])?;
            em.patch("scroll-view", &part("scroll"), &[list.scroll_look()])?;
            let height = px("height", list.height());
            em.patch("view", &part("content"), &[height])
        })?;
        self.refresh(out, id)
    }

    /// The scroll-view of a list has another size, or is somewhere else.
    pub fn moved(
        &mut self,
        out: Out,
        id: &str,
        view: &str,
        size: Option<(f64, f64)>,
        scroll: Option<f64>,
        is_turned: bool,
    ) -> io::Result<()> {
        let Some(list) = self.lists.get_mut(id) else {
            return Ok(());
        };
        if list.view != view {
            list.view = view.to_owned();
        }
        // While something around it is hidden, it has no size. It stays as it was, as it is most likely to come back
        // with the same one, and would be seen in one column until everybody has heard of that.
        let size = size.filter(|s| *s != (0.0, 0.0) || list.size.0 <= 0.0);
        let height = list.height();
        let first = (!list.columns.is_empty()).then(|| list.width_of(0));
        let was_folded = list.is_folded();
        // On the screen: it says it along its lines if it is turned.
        if size.is_some() && !list.has_bands {
            list.is_kept = list.writing.is_vertical() && !is_turned;
        }
        let is_turned = list.writing.is_vertical() && !list.has_bands && !list.is_kept;
        let on_screen = size.map(|s| if is_turned { (s.1, s.0) } else { s });
        if on_screen.is_some_and(|s| list.wants_bands(s) != list.has_bands) {
            list.has_bands = !list.has_bands;
            list.scroll = 0.0;
            self.turn(&mut *out, id)?;
            // It says its new size soon.
            return Ok(());
        }
        if let Some((width, height)) = size {
            list.stretch_letters(height - list.size.1);
            let sides = list.space.left + list.space.right;
            list.size = ((width - sides).max(0.0), height);
        }
        let is_other = first.is_some_and(|f| f != list.width_of(0));
        let old = list.scroll;
        list.scroll = scroll.unwrap_or(old).max(0.0);
        let has_scrolled = list.scroll != old;
        if list.height() != height {
            let (part, props) = (
                format!("{}-content", list.prefix),
                [px("height", list.height())],
            );
            Emitter::new(&mut *out).frame(|em| em.patch("view", &part, &props))?;
        }
        let is_folded = list.is_folded();
        if is_folded != was_folded {
            self.show_cells(&mut *out, id)?;
        } else if is_other && !is_folded {
            self.show_widths(&mut *out, id, 0)?;
        }
        if has_scrolled {
            self.close(&mut *out)?;
        }
        // Items don't change from scrolling.
        match size {
            Some(_) => self.refresh(out, id),
            None => self.ask(out, id),
        }
    }

    /// Something was done with the header of a table. `None` if this isn't about one. Otherwise,
    /// whether it was handled.
    pub fn on_header(
        &mut self,
        out: Out,
        kind: &str,
        part: &str,
        props: &[Prop],
    ) -> io::Result<Option<bool>> {
        let Some(id) = self.parts.get(local(part)).cloned() else {
            return Ok(None);
        };
        let Some(list) = self.lists.get_mut(&id) else {
            return Ok(None);
        };
        let rest = local(part)
            .strip_prefix(&list.prefix)
            .and_then(|r| r.strip_prefix('-'));
        let Some((is_grip, at)) = rest.and_then(|r| {
            let (kind, at) = r.split_at_checked(1)?;
            let at: usize = at.parse().ok()?;
            matches!(kind, "h" | "g").then_some((kind == "g", at))
        }) else {
            return Ok(None);
        };
        if at >= list.columns.len() || !matches!(text(props, "button"), "" | "0") {
            return Ok(Some(false));
        }
        let seat = Some(text(props, "seat")).filter(|s| !s.is_empty());
        let seat = seat.map(|s| Prop::val("seat", s.to_owned()));
        let x = mirror::across(props).unwrap_or(0.0);
        match (kind, is_grip) {
            ("pointerdown", false) => {
                let column = list.columns[at].name.clone();
                let is_sorted = list.props.get("sort") == Some(&column);
                let mut sort = vec![Prop::val("column", column)];
                // Once more is the other way around.
                if is_sorted && !list.props.contains_key("descending") {
                    sort.push(Prop::flag("descending"));
                }
                sort.extend(seat);
                self.event(out, "sort", &id, &sort)?;
            }
            ("pointerdown", true) => list.resizing = Some((at, x, list.width_of(at))),
            ("pointermove", true) => {
                let Some((at, from, width)) = list.resizing else {
                    return Ok(Some(false));
                };
                let width = (width + x - from).round().clamp(NARROWEST, 4000.0);
                if width != list.columns[at].width {
                    list.columns[at].width = width;
                    self.show_widths(out, &id, at)?;
                    // The first one may have more or less space now.
                    if at > 0 {
                        self.show_widths(out, &id, 0)?;
                    }
                }
            }
            ("pointerup" | "lostpointercapture", true) => {
                if list.resizing.take().is_some() {
                    let widths = list
                        .columns
                        .iter()
                        .map(|c| format!("{}={}", c.name, c.width));
                    let widths = widths.collect::<Vec<_>>().join(" ");
                    let mut props = vec![Prop::val("widths", widths)];
                    props.extend(seat);
                    self.event(out, "columns", &id, &props)?;
                }
            }
            _ => return Ok(Some(false)),
        }
        Ok(Some(true))
    }

    /// Whether a list, or the one that an item is in, is on a phone
    fn is_on_phone(&self, id: &str) -> bool {
        let list = self.items.get(id).map_or(id, |i| i.list.as_str());
        self.lists.get(list).is_some_and(List::is_on_phone)
    }

    /// What an item wants to hear about
    fn item_events(&self, id: &str, is_draggable: bool) -> Prop {
        let events = match (self.is_on_phone(id) || self.can_swipe(id), is_draggable) {
            (true, _) => "pointerdown, pointermove, pointerup, pointercancel, dblclick",
            (_, true) => "pointerdown, pointermove, pointerup, dblclick",
            _ => "pointerdown, dblclick",
        };
        Prop::val("events", events)
    }

    /// The columns of a table are next to each other now, or not any more.
    fn show_cells(&self, out: Out, id: &str) -> io::Result<()> {
        let list = &self.lists[id];
        if list.columns.is_empty() {
            return Ok(());
        }
        Emitter::new(out).frame(|em| {
            em.patch(
                "view",
                &format!("{}-head", list.prefix),
                &[list.header_look()],
            )?;
            for item in self.items.values().filter(|i| i.list == id) {
                for i in 0..list.columns.len() {
                    em.patch("view", &format!("{}-c{i}", item.prefix), &list.cell(i, ""))?;
                }
            }
            Ok(())
        })
    }

    /// A list is on another device than before, but its items may have been asked for already.
    fn show_items(&self, out: Out, id: &str) -> io::Result<()> {
        let is_draggable = self.lists[id].props.contains_key("draggable");
        let row = self.lists[id].row();
        Emitter::new(&mut *out).frame(|em| {
            let mut items = self.items.iter().filter(|(_, i)| i.list == id);
            items.try_for_each(|(item, i)| {
                let events = self.item_events(item, is_draggable);
                em.patch(row, &format!("{}-root", i.prefix), &[events])
            })
        })?;
        self.show_cells(out, id)
    }

    /// The column `at` has another width.
    fn show_widths(&self, out: Out, id: &str, at: usize) -> io::Result<()> {
        let list = &self.lists[id];
        let width = [list.cell_width(at)];
        Emitter::new(out).frame(|em| {
            em.patch("view", &format!("{}-h{at}", list.prefix), &width)?;
            let mut end = 0.0;
            for i in 0..list.columns.len() - 1 {
                end += list.width_of(i);
                if i >= at {
                    let part = format!("{}-g{i}", list.prefix);
                    em.patch("view", &part, &[px("start", list.space.left + end - 5.0)])?;
                }
            }
            for item in self.items.values().filter(|i| i.list == id) {
                em.patch("view", &format!("{}-c{at}", item.prefix), &width)?;
            }
            Ok(())
        })
    }

    /// Returns whether something came of it.
    pub fn on_event(
        &mut self,
        out: Out,
        kind: &str,
        owner: &str,
        props: &[Prop],
    ) -> io::Result<bool> {
        let index = self.items.get(owner).map(|i| i.index);
        let id = match self.items.get(owner) {
            Some(item) => item.list.clone(),
            None => owner.to_owned(),
        };
        let is_on_phone = self.is_on_phone(owner);
        if kind == "pointerdown" {
            self.note_finger(&id, props);
        }
        let followed = is_on_phone || phone::is_finger(false, props) && self.can_swipe(owner);
        let Some(list) = self.lists.get_mut(&id) else {
            return Ok(false);
        };
        let seat = Some(text(props, "seat")).filter(|s| !s.is_empty());
        let seat = seat.map(|s| Prop::val("seat", s.to_owned()));
        let (extend, toggle) = (
            flag(props, "mod-shift"),
            flag(props, "mod-ctrl") || flag(props, "mod-meta"),
        );
        let is_primary = matches!(text(props, "button"), "" | "0");
        let mut to = None;
        let mut handled = true;
        let mut taps = false;
        let is_new = match (kind, index) {
            ("focus" | "blur", _) => {
                let had_focus = list.has_focus;
                list.has_focus = kind == "focus";
                let kind = if list.has_focus { "focus" } else { "blur" };
                let events = list.props.get("events").map_or("", String::as_str);
                let is_wanted = events.split([',', ' ']).any(|e| e == kind);
                if had_focus || list.has_focus {
                    self.tell_actions(&mut *out, &id, props)?;
                }
                if is_wanted {
                    let names = ["seat", "over"];
                    let known = props.iter().filter(|p| names.contains(&p.key())).cloned();
                    self.event(&mut *out, kind, &id, &known.collect::<Vec<_>>())?;
                }
                self.refresh(out, &id)?;
                return Ok(true);
            }
            ("pointerdown", Some(index)) if followed && is_primary => {
                list.touched = Some(index);
                return Ok(true);
            }
            // What was open is opened again.
            ("pointerup", Some(index)) if list.touched.take() == Some(index) => {
                list.choose(index, extend, toggle);
                taps = list.props.get("tap").is_some_and(|t| t == "open");
                true
            }
            ("pointercancel", Some(_)) => {
                (list.touched, list.pressed) = (None, None);
                return Ok(true);
            }
            ("pointerdown", Some(index)) => {
                list.touched = None;
                // Others may open a menu for all that are selected.
                handled = is_primary;
                let is_plain = is_primary && !extend && !toggle;
                let is_in = list.selected.contains(index);
                list.pressed = (is_primary && list.props.contains_key("draggable"))
                    .then(|| (index, along(props), is_plain && is_in));
                // Then it could be about all that are selected.
                if list.pressed.is_some_and(|(.., waits)| waits) {
                    list.current = Some(index);
                    self.refresh(out, &id)?;
                    return Ok(true);
                }
                (is_primary || !list.selected.contains(index))
                    && list.choose(index, extend && is_primary, toggle && is_primary)
            }
            // It may have another index by now.
            ("pointermove", Some(index)) => {
                let Some((_, (x, y), _)) = list.pressed else {
                    return Ok(false);
                };
                let to_there = along(props);
                if (to_there.0 - x).hypot(to_there.1 - y) >= FAR {
                    list.pressed = None;
                    let mut drag = vec![Prop::val("index", index.to_string())];
                    drag.extend(seat);
                    self.event(out, "dragstart", &id, &drag)?;
                }
                return Ok(true);
            }
            ("pointerup", Some(index)) => match list.pressed.take() {
                Some((.., true)) => list.choose(index, false, false),
                _ => return Ok(false),
            },
            // Next to all of them
            ("pointerdown", None)
                if !extend && !toggle && matches!(text(props, "button"), "" | "0") =>
            {
                let had = !list.selected.is_empty();
                list.selected = Ranges::default();
                handled = false;
                had
            }
            ("dblclick", Some(index)) => {
                let mut open = vec![Prop::val("index", index.to_string())];
                open.extend(seat);
                // What is opened comes out of the item.
                open.extend(opening::place(props).map(|from| Prop::val("from", from)));
                let is_held = |p: &&Prop| matches!(p.key(), "mod-ctrl" | "mod-meta");
                open.extend(props.iter().filter(is_held).cloned());
                self.event(out, "open", &id, &open)?;
                return Ok(true);
            }
            // It is for something in an item.
            ("keydown", _) if !matches!(local(text(props, "target")), t if t.is_empty() || t == format!("{}-root", list.prefix)) =>
            {
                return Ok(false);
            }
            ("keydown", _) => match text(props, "key") {
                "Enter" if !toggle => {
                    // One can be where the arrow keys go on from without being selected any more.
                    let is_chosen =
                        |i: &usize| list.selection == Selection::None || list.selected.contains(*i);
                    let Some(index) = list.current.filter(is_chosen) else {
                        return Ok(false);
                    };
                    let mut open = vec![Prop::val("index", index.to_string())];
                    open.extend(seat);
                    self.event(out, "open", &id, &open)?;
                    return Ok(true);
                }
                "a" if toggle && list.selection == Selection::Multiple => list.select_all(),
                key @ ("ArrowDown" | "ArrowUp") if flag(props, "mod-alt") && !toggle => {
                    if !list.has_letters() {
                        return Ok(false);
                    }
                    let Some((index, top)) = list.next_letter(key == "ArrowDown") else {
                        return Ok(true);
                    };
                    to = Some(top);
                    list.choose(index, extend, false)
                }
                // Those with other keys mean something else.
                _ if toggle || flag(props, "mod-alt") => return Ok(false),
                key => {
                    let Some(index) = list.target_of(key) else {
                        return Ok(false);
                    };
                    // At an end, a controller goes on to what is next to the list.
                    let is_end = list.current == Some(index);
                    if is_end && flag(props, "directional") && key.starts_with("Arrow") {
                        return Ok(false);
                    }
                    let (index, seen) = list.past_heading(index, key);
                    to = list.scroll_for(seen);
                    list.choose(index, extend, false)
                }
            },
            ("activate-action", None)
                if text(props, "name") == "select-all" && list.selection == Selection::Multiple =>
            {
                list.select_all()
            }
            _ => return Ok(false),
        };
        if is_new {
            let mut selected = vec![Prop::val("selected", list.selected.to_string())];
            let current = list.current;
            selected.extend(current.map(|c| Prop::val("current", c.to_string())));
            selected.extend(seat.clone());
            self.event(&mut *out, "select", &id, &selected)?;
            if let Some(index) = current.filter(|_| taps) {
                let mut open = vec![Prop::val("index", index.to_string())];
                open.extend(seat);
                open.extend(opening::place(props).map(|from| Prop::val("from", from)));
                self.event(&mut *out, "open", &id, &open)?;
            }
        }
        self.scroll(out, &id, to)?;
        self.refresh(out, &id)?;
        Ok(handled)
    }

    fn scroll(&mut self, out: Out, id: &str, to: Option<f64>) -> io::Result<()> {
        let (Some(to), Some(list)) = (to, self.lists.get_mut(id)) else {
            return Ok(());
        };
        list.scroll = to;
        // It is ours, so this can go right to the compositor.
        let viewport = format!("{}-viewport", expansion_prefix(&list.view));
        let props = [px("y", to)];
        Emitter::new(out).frame(|em| em.message("scroll-to", &viewport, &props))
    }

    /// `.select`, `.reveal` and `.focus`
    pub fn message(&mut self, out: Out, kind: &str, id: &str, props: &[Prop]) -> io::Result<()> {
        let Some(list) = self.lists.get_mut(id) else {
            return Ok(());
        };
        if kind == "focus" {
            let root = format!("{}-root", list.prefix);
            return Emitter::new(out).frame(|em| em.message("focus", &root, props));
        }
        let index = match kind {
            "select" => {
                list.select(text(props, "selected"));
                list.current
            }
            _ => text(props, "index").parse().ok(),
        };
        let to = index.and_then(|i| list.scroll_for(i.min(list.count.saturating_sub(1))));
        self.scroll(out, id, to)?;
        self.refresh(out, id)
    }

    /// Returns whether it was one of ours.
    pub fn destroy(&mut self, out: Out, id: &str) -> io::Result<bool> {
        let list = self.lists.remove(id);
        // Nobody says that the focus is gone if what had it is.
        let is_told = |l: &&List| l.has_focus && l.selection == Selection::Multiple;
        if let Some(list) = list.as_ref().filter(is_told) {
            let actions = format!("{}-actions", list.prefix);
            Emitter::new(&mut *out).frame(|em| em.destroy("app-actions", &actions))?;
        }
        if list.is_some() {
            if self.swipes.is_in(id) {
                self.swipes = swipe::Swipes::default();
            }
            self.parts.retain(|_, owner| owner != id);
            return Ok(true);
        }
        let Some(item) = self.items.remove(id) else {
            return Ok(false);
        };
        if let Some(list) = self.lists.get_mut(&item.list)
            && list.pressed.is_some_and(|(index, ..)| index == item.index)
        {
            list.pressed = None;
        }
        // There can be hundreds at once, so without looking at all the others.
        self.parts.remove(&format!("{}-root", item.prefix));
        if self.swipes.is_about(id) {
            self.swipes = swipe::Swipes::default();
            let prefix = &item.prefix;
            Emitter::new(out).frame(|em| {
                em.destroy("view", &format!("{prefix}-swipes"))?;
                em.destroy("timer", &format!("{prefix}-swiped"))
            })?;
        }
        Ok(true)
    }
}

fn local(id: &str) -> &str {
    id.split_once(':').map_or(id, |(_, local)| local)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn space_from_classes() {
        let space = Space::parse("p-list px-3 pt-[7px] pb-safe flex-1", 2.0);
        let expected = Space {
            top: 7.0,
            right: 12.0,
            bottom: 2.0,
            left: 12.0,
        };
        assert_eq!(space, expected);
        assert_eq!(Space::sides("p-list pt-4 pe-1 pb-2"), "px-list pe-1");
    }

    #[test]
    fn ranges() {
        let mut ranges = Ranges::parse("7 3-5 9-20 x 6", 12);
        assert_eq!(ranges.to_string(), "3-7 9-11");
        ranges.remove(4);
        ranges.remove(9);
        ranges.remove(8);
        assert_eq!(ranges.to_string(), "3 5-7 10-11");
        assert!(ranges.contains(6) && !ranges.contains(4) && !ranges.contains(0));
        ranges.limit(7);
        assert_eq!(ranges.to_string(), "3 5-6");
        assert_eq!(Ranges::parse("all", 3).to_string(), "0-2");
        assert_eq!(Ranges::parse("all", 0).to_string(), "");
    }
}

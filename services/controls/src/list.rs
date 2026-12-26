//! `list-view` and `grid-view`: any number of items that one can select, of which only those
//! near what can be seen exist as objects. See `LISTS.md`.
//!
//! The app says how many there are, and gets told with `!range` which ones to make.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::io::{self, Write};

use byo::Prop;
use byo::emitter::Emitter;

use crate::state::{expansion_prefix, number};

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
        for part in text.split([' ', ',']) {
            let (first, last) = part.split_once('-').unwrap_or((part, part));
            if let (Ok(first), Ok(last)) = (first.parse(), last.parse()) {
                ranges.add(first, last, count);
            }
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

struct List {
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
    /// Of what can be seen.
    size: (f64, f64),
    /// The scroll-view that it is in.
    view: String,
    scroll: f64,
    /// The items that the app was last asked for.
    /// Which item was pressed, and where, while it can still be dragged. The flag says that it was
    /// selected before, maybe with others that are dragged as well.
    pressed: Option<(usize, (f64, f64), bool)>,
    asked: Option<(usize, usize)>,
}

struct Item {
    list: String,
    prefix: String,
    index: usize,
    class: String,
    /// Someone changes it, so it doesn't look as if it were selected.
    is_editing: bool,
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
}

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

    fn length(&self, name: &str, default: f64) -> f64 {
        let value = self.props.get(name).and_then(|v| number(v));
        value.filter(|v| *v > 0.0).unwrap_or(default)
    }

    fn item_height(&self) -> f64 {
        self.length("item-height", if self.is_grid() { 112.0 } else { 28.0 })
    }

    /// How many are next to each other.
    fn columns(&self) -> usize {
        match self.is_grid() {
            true => (self.size.0 / self.length("item-width", 112.0))
                .floor()
                .max(1.0) as usize,
            false => 1,
        }
    }

    fn height(&self) -> f64 {
        let rows = self.count.div_ceil(self.columns());
        (rows as f64 * self.item_height()).min(MAX_LENGTH)
    }

    fn update(&mut self, props: HashMap<String, String>) {
        let before = self.props.get("selected").cloned();
        self.props = props;
        self.count = self.length("count", 0.0) as usize;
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
    }

    fn select(&mut self, selected: &str) {
        self.selected = Ranges::parse(selected, self.count);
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
            (true, true) => "bg-selected",
            (true, false) => "bg-selected-inactive",
            _ => "",
        };
        let mut props = Vec::new();
        let (row, column) = (item.index / columns, item.index % columns);
        let corners = if self.is_grid() {
            "rounded-lg"
        } else {
            "w-full rounded-item"
        };
        let class = format!("absolute overflow-hidden {corners} {look} {}", item.class);
        props.push(Prop::val("class", class.trim().to_owned()));
        if self.is_grid() {
            // What is left over goes between them.
            let width = self.length("item-width", 112.0);
            let space = (self.size.0 / columns as f64).max(width);
            props.push(px("left", column as f64 * space + (space - width) / 2.0));
            props.push(px("width", width));
        } else {
            props.push(px("left", 0.0));
        }
        props.push(px("top", row as f64 * self.item_height()));
        props.push(px("height", self.item_height()));
        if item.index >= self.count {
            props.push(Prop::flag("hidden"));
        }
        props
    }

    /// The first and the last item that are at most `margin` away from what can be seen.
    fn near(&self, margin: f64) -> Option<(usize, usize)> {
        let last = self.count.checked_sub(1)?;
        let row = |y: f64| (y.max(0.0) / self.item_height()) as usize;
        let columns = self.columns();
        let first = row(self.scroll - margin) * columns;
        let end = (row(self.scroll + self.size.1 + margin) + 1).saturating_mul(columns) - 1;
        Some((first.min(last), end.min(last)))
    }

    /// Where to scroll for an item to be seen, if it can't be now.
    fn scroll_for(&self, index: usize) -> Option<f64> {
        let height = self.item_height();
        let top = (index / self.columns()) as f64 * height;
        let to = if top < self.scroll {
            top
        } else if top + height > self.scroll + self.size.1 {
            (top + height - self.size.1).max(0.0)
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
                "ArrowRight" | "ArrowLeft" if self.is_grid() => Some(0),
                _ => None,
            };
        };
        let columns = self.columns();
        let page = (self.size.1 / self.item_height()).floor().max(1.0) as usize * columns;
        Some(match key {
            "ArrowUp" => at.checked_sub(columns).unwrap_or(at),
            "ArrowDown" if at + columns <= last => at + columns,
            // From the row before the last, which isn't full
            "ArrowDown" if at / columns < last / columns => last,
            "ArrowDown" => at,
            "ArrowLeft" if self.is_grid() => at.saturating_sub(1),
            "ArrowRight" if self.is_grid() => (at + 1).min(last),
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
}

/// How far one has to move something that is pressed until it is dragged.
const FAR: f64 = 6.0;

/// Where on the screen an event was
fn place(props: &[Prop]) -> (f64, f64) {
    let number = |name| text(props, name).parse().unwrap_or(0.0);
    (number("client-x"), number("client-y"))
}

type Out<'a> = &'a mut dyn Write;

impl Lists {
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
                class: props.remove("class").unwrap_or_default(),
                shown: Vec::new(),
            };
            if let Some(list) = self.lists.get(&item.list) {
                item.shown = list.item_props(&item);
            } else {
                tracing::warn!("{id} is a list-item that isn't in a list");
            }
            let mut shown = item.shown.clone();
            let list = self.lists.get(&item.list);
            let events = match list.is_some_and(|l| l.props.contains_key("draggable")) {
                true => "pointerdown, pointermove, pointerup, dblclick",
                false => "pointerdown, dblclick",
            };
            shown.push(Prop::val("events", events));
            self.parts.insert(format!("{prefix}-root"), id.to_owned());
            self.items.insert(id.to_owned(), item);
            return Emitter::new(out).frame(|em| {
                em.expanded_with(seq, |em| {
                    em.upsert_with("view", &format!("{prefix}-root"), &shown, |em| {
                        em.slot_push("_")?;
                        em.pop()
                    })
                })
            });
        }

        let list = self.lists.entry(id.to_owned()).or_insert_with(|| List {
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
            view: String::new(),
            scroll: 0.0,
            asked: None,
            pressed: None,
        });
        list.kind = kind;
        list.update(props);
        for part in ["root", "scroll", "content"] {
            let part = format!("{prefix}-{part}");
            self.parts.insert(part, id.to_owned());
        }
        let class = list.props.get("class").map_or("", String::as_str);
        let mut root = vec![
            Prop::val(
                "class",
                format!("relative flex flex-col overflow-clip {class}"),
            ),
            Prop::val("events", "keydown, focus, blur, pointerdown"),
            Prop::flag("focusable"),
        ];
        for name in ["width", "height", "autofocus"] {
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
                    // It tells this daemon anyway, without events to itself.
                    let class = [
                        Prop::val("class", "flex-1 min-h-0"),
                        Prop::val("events", "none"),
                    ];
                    em.upsert_with("scroll-view", &format!("{prefix}-scroll"), &class, |em| {
                        em.upsert_with("view", &format!("{prefix}-content"), &content, |em| {
                            em.slot_push("_")?;
                            em.pop()
                        })
                    })
                })
            })
        })?;
        self.refresh(out, id)
    }

    /// Show what has changed, and ask for items that will be needed soon.
    fn refresh(&mut self, out: Out, id: &str) -> io::Result<()> {
        let Some(list) = self.lists.get_mut(id) else {
            return Ok(());
        };
        let mut changed = Vec::new();
        for item in self.items.values_mut().filter(|i| i.list == id) {
            let props = list.item_props(item);
            if props != item.shown {
                changed.push((format!("{}-root", item.prefix), props.clone()));
                item.shown = props;
            }
        }
        if !changed.is_empty() {
            Emitter::new(&mut *out).frame(|em| {
                changed
                    .iter()
                    .try_for_each(|(part, props)| em.patch("view", part, props))
            })?;
        }
        if list.size.1 <= 0.0 {
            return Ok(());
        }
        let needed = list.near(list.size.1 / 4.0);
        let is_there = match (needed, list.asked) {
            (Some(needed), Some(asked)) => asked.0 <= needed.0 && needed.1 <= asked.1,
            (None, None) => true,
            _ => false,
        };
        if is_there {
            return Ok(());
        }
        list.asked = list.near(list.size.1);
        let Some((first, last)) = list.asked else {
            return Ok(());
        };
        let props = [
            Prop::val("first", first.to_string()),
            Prop::val("last", last.to_string()),
        ];
        self.event(out, "range", id, &props)
    }

    /// The scroll-view of a list has another size, or is somewhere else.
    pub fn moved(
        &mut self,
        out: Out,
        id: &str,
        view: &str,
        size: Option<(f64, f64)>,
        scroll: Option<f64>,
    ) -> io::Result<()> {
        let Some(list) = self.lists.get_mut(id) else {
            return Ok(());
        };
        if list.view != view {
            list.view = view.to_owned();
        }
        let height = list.height();
        list.size = size.unwrap_or(list.size);
        list.scroll = scroll.unwrap_or(list.scroll).max(0.0);
        if list.height() != height {
            let (part, props) = (
                format!("{}-content", list.prefix),
                [px("height", list.height())],
            );
            Emitter::new(&mut *out).frame(|em| em.patch("view", &part, &props))?;
        }
        self.refresh(out, id)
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
        let Some(list) = self.lists.get_mut(&id) else {
            return Ok(false);
        };
        let seat = Some(text(props, "seat")).filter(|s| !s.is_empty());
        let seat = seat.map(|s| Prop::val("seat", s.to_owned()));
        let (extend, toggle) = (
            flag(props, "mod-shift"),
            flag(props, "mod-ctrl") || flag(props, "mod-meta"),
        );
        let mut to = None;
        let mut handled = true;
        let is_new = match (kind, index) {
            ("focus" | "blur", _) => {
                list.has_focus = kind == "focus";
                self.refresh(out, &id)?;
                return Ok(true);
            }
            ("pointerdown", Some(index)) => {
                let is_primary = matches!(text(props, "button"), "" | "0");
                // Others may open a menu for all that are selected.
                handled = is_primary;
                let is_plain = is_primary && !extend && !toggle;
                let is_in = list.selected.contains(index);
                list.pressed = (is_primary && list.props.contains_key("draggable"))
                    .then(|| (index, place(props), is_plain && is_in));
                // Then it could be about all that are selected.
                if list.pressed.is_some_and(|(.., waits)| waits) {
                    list.current = Some(index);
                    self.refresh(out, &id)?;
                    return Ok(true);
                }
                (is_primary || !list.selected.contains(index))
                    && list.choose(index, extend && is_primary, toggle && is_primary)
            }
            ("pointermove", Some(_)) => {
                let Some((from, (x, y), _)) = list.pressed else {
                    return Ok(false);
                };
                let to_there = place(props);
                if (to_there.0 - x).hypot(to_there.1 - y) >= FAR {
                    list.pressed = None;
                    let mut drag = vec![Prop::val("index", from.to_string())];
                    drag.extend(seat);
                    self.event(out, "dragstart", &id, &drag)?;
                }
                return Ok(true);
            }
            ("pointerup", Some(_)) => match list.pressed.take() {
                Some((index, _, true)) => list.choose(index, false, false),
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
                self.event(out, "open", &id, &open)?;
                return Ok(true);
            }
            // It is for something in an item.
            ("keydown", _) if !matches!(local(text(props, "target")), t if t.is_empty() || t == format!("{}-root", list.prefix)) =>
            {
                return Ok(false);
            }
            ("keydown", _) => match text(props, "key") {
                "Enter" if !toggle && list.current.is_some() => {
                    let index = list.current.unwrap_or(0);
                    let mut open = vec![Prop::val("index", index.to_string())];
                    open.extend(seat);
                    self.event(out, "open", &id, &open)?;
                    return Ok(true);
                }
                "a" if toggle && list.selection == Selection::Multiple => {
                    let all = Ranges::parse("all", list.count);
                    std::mem::replace(&mut list.selected, all) != list.selected
                }
                // Those with other keys mean something else.
                _ if toggle || flag(props, "mod-alt") => return Ok(false),
                key => {
                    let Some(index) = list.target_of(key) else {
                        return Ok(false);
                    };
                    to = list.scroll_for(index);
                    list.choose(index, extend, false)
                }
            },
            _ => return Ok(false),
        };
        if is_new {
            let mut selected = vec![Prop::val("selected", list.selected.to_string())];
            let current = list.current.map(|c| Prop::val("current", c.to_string()));
            selected.extend(current);
            selected.extend(seat);
            self.event(out, "select", &id, &selected)?;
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
    pub fn destroy(&mut self, id: &str) -> bool {
        let is_ours = self.lists.remove(id).is_some() || self.items.remove(id).is_some();
        if is_ours {
            self.parts.retain(|_, owner| owner != id);
        }
        is_ours
    }
}

fn local(id: &str) -> &str {
    id.split_once(':').map_or(id, |(_, local)| local)
}

#[cfg(test)]
mod tests {
    use super::*;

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

//! `source-list`: what one can choose from in a sidebar, all in one look. See “Lists of a sidebar” in
//! `LISTS.md`.
//!
//! It works like a `list-view`, but all items exist, so they can be of any height, and say what is in them
//! instead of drawing it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;

use byo::protocol::Prop;
use byo_kit::localized::second::{self, Kind};
use byo_kit::native::Native;

use crate::bars::{Answer, Em, Out};
use crate::bottom::{Entries, Entry};
use crate::forms::{class, frame, text};
use crate::list::Ranges;
use crate::native;
use crate::phone;
use crate::rows::draw_second;
use crate::state::{Daemon, expansion_prefix, number};

const LIST: &str = "source-list";
const ITEM: &str = "source-item";

/// How far something has to be moved until it is dragged
const FAR: f64 = 6.0;

/// What an item looks like in such a band, if that is how people write: as wide as it is high otherwise, and as high as the longest one
/// next to it
const BAND: &str = "flow-auto vertical-ui:w-item vertical-ui:h-auto vertical-ui:max-h-44";

struct List {
    prefix: String,
    props: HashMap<String, String>,
    selected: Ranges,
    /// Whether it is a page of its own, so that nothing looks selected
    is_alone: bool,
    /// The platform draws and scrolls it.
    is_native: bool,
    /// Where keys go on from
    current: Option<usize>,
    /// How many the app was last asked for
    asked: usize,
    /// What is pressed and could be dragged, and where that was
    pressed: Option<(usize, (f64, f64))>,
    /// What a finger is on, which is chosen once that is lifted, as it may only want to scroll
    touched: Option<usize>,
    /// How wide what scrolls is, once that is known
    width: f64,
}

struct Item {
    list: String,
    prefix: String,
    index: usize,
    props: HashMap<String, String>,
    /// A heading whose items aren't shown
    is_closed: bool,
    /// Its heading is closed.
    is_hidden: bool,
    /// What it looks like now
    shown: Vec<Prop>,
    /// The platform draws it, except for what the app has in it.
    is_native: bool,
    /// The platform has no picture for its icon, so ours is there, this large.
    drawn_icon: Option<f64>,
}

#[derive(Default)]
pub struct Sources {
    lists: HashMap<String, List>,
    items: HashMap<String, Item>,
    /// By the start of the IDs of their parts
    prefixes: HashMap<String, String>,
    /// The list in which someone has just chosen something, for a `navigation-view` around it
    chosen: Option<String>,
    native: Native,
    /// Items are in bands, so → goes to the next one, and ↓ to the one below.
    is_vertical: bool,
}

fn get<'a>(props: &'a [Prop], name: &str) -> Option<&'a str> {
    props.iter().find_map(|p| match p {
        Prop::Value { key, value } if key == name => Some(value.as_ref()),
        _ => None,
    })
}

fn place(props: &[Prop]) -> (f64, f64) {
    let at = |name| get(props, name).and_then(number).unwrap_or(0.0);
    (at("client-x"), at("client-y"))
}

fn is_set(props: &HashMap<String, String>, name: &str) -> bool {
    props.get(name).is_some_and(|v| v != "false")
}

/// The same in bands. Each has `columns` of `stops` next to each other, and begins again with each of `groups`.
fn step_in_bands(
    stops: &[usize],
    groups: &[usize],
    columns: usize,
    at: Option<usize>,
    key: &str,
) -> Option<usize> {
    let key = match key {
        "ArrowRight" => "ArrowDown",
        "ArrowLeft" => "ArrowUp",
        "ArrowDown" | "ArrowUp" if at.is_some() => {
            // The heading of a group is the first one in its band.
            let group = |at: usize| groups.iter().rfind(|g| **g <= at).copied();
            let place = |at: usize| {
                let first = group(at).unwrap_or(0);
                let before = stops.iter().filter(|s| **s >= first && **s < at).count();
                let before = before + usize::from(groups.contains(&first));
                (first, before / columns, before % columns)
            };
            let mut bands: Vec<(usize, usize)> =
                stops.iter().map(|s| (place(*s).0, place(*s).1)).collect();
            bands.dedup();
            let (first, band, column) = place(at?);
            let now = bands.iter().position(|b| *b == (first, band))?;
            let to = match key {
                "ArrowDown" => now + 1,
                _ => now.checked_sub(1).unwrap_or(usize::MAX),
            };
            let Some(to) = bands.get(to) else {
                return at;
            };
            let there = stops.iter().filter(|s| (place(**s).0, place(**s).1) == *to);
            return there.min_by_key(|s| place(**s).2.abs_diff(column)).copied();
        }
        key => key,
    };
    step(stops, at, key)
}

/// Where a key goes from `at`, if only `stops` can be chosen
fn step(stops: &[usize], at: Option<usize>, key: &str) -> Option<usize> {
    let after = |at: usize| stops.iter().copied().find(|s| *s > at);
    let before = |at: usize| stops.iter().copied().rfind(|s| *s < at);
    let (first, last) = (*stops.first()?, *stops.last()?);
    match (key, at) {
        ("Home", _) | ("ArrowDown", None) => Some(first),
        ("End", _) | ("ArrowUp", None) => Some(last),
        ("ArrowDown", Some(at)) => Some(after(at).unwrap_or(last)),
        ("ArrowUp", Some(at)) => Some(before(at).unwrap_or(first)),
        _ => None,
    }
}

impl List {
    fn count(&self) -> usize {
        let count = self.props.get("count").and_then(|c| c.parse().ok());
        count.unwrap_or(0)
    }

    /// Whether things are in others, which can be far in
    fn is_tree(&self) -> bool {
        is_set(&self.props, "tree")
    }

    fn root(&self) -> String {
        format!("{}-root", self.prefix)
    }

    /// What a platform has to know that draws it
    fn native_state(&self) -> [Prop; 2] {
        [
            match self.is_alone {
                true => Prop::flag("alone"),
                false => Prop::remove("alone"),
            },
            Prop::val("selected", self.selected.to_string()),
        ]
    }

    fn draw(&self, em: &mut Em) -> io::Result<()> {
        let part = |name: &str| format!("{}-{name}", self.prefix);
        let look = self.props.get("class").map_or("", String::as_str);
        let skin = if self.is_native {
            ""
        } else {
            "skin-source-list"
        };
        // Lines that go from top to bottom are next to each other, in bands from left to right. It still scrolls down, as
        // a sidebar is high and narrow. What is far in a tree has no space in those, so that has one row.
        let (flow, bands) = match self.is_tree() {
            true => ("flow-auto", ""),
            false => (
                "flow-normal",
                " vertical-ui:flex-row vertical-ui:flex-wrap vertical-ui:gap-y-2",
            ),
        };
        let mut root = vec![
            class(format!(
                "relative flex flex-col overflow-clip {flow} {skin} {look}"
            )),
            Prop::val("events", "keydown"),
        ];
        root.push(match self.props.get("focusable") {
            Some(who) if !who.is_empty() => Prop::val("focusable", who.clone()),
            _ => Prop::flag("focusable"),
        });
        for name in ["autofocus", "aria-label"] {
            root.extend(self.props.get(name).map(|value| match value.is_empty() {
                true => Prop::flag(name),
                false => Prop::val(name, value.clone()),
            }));
        }
        if self.is_native {
            root.push(Prop::val("widget", LIST));
            let state = self.native_state().into_iter();
            root.extend(state.filter(|p| !matches!(p, Prop::Remove { .. })));
            return em.upsert_with("native", &self.root(), &root, |em| {
                em.slot_push("_")?;
                em.pop()
            });
        }
        em.upsert_with("view", &self.root(), &root, |em| {
            let look = [
                class(format!("{flow} w-full flex-1 min-h-0")),
                Prop::val("events", "none"),
            ];
            em.upsert_with("scroll-view", &part("scroll"), &look, |em| {
                // The space around them scrolls with them, so that what is selected isn't cut off.
                let look = format!(
                    "w-full self-start shrink-0 flex flex-col gap-px p-sidebar mb-safe{bands}"
                );
                em.upsert_with("view", &part("all"), &[class(look)], |em| {
                    em.slot_push("_")?;
                    em.pop()
                })
            })
        })
    }
}

impl Item {
    fn get(&self, name: &str) -> &str {
        self.props.get(name).map_or("", String::as_str)
    }

    fn is(&self, name: &str) -> bool {
        is_set(&self.props, name)
    }

    fn part(&self, name: &str) -> String {
        format!("{}-{name}", self.prefix)
    }

    fn can_close(&self) -> bool {
        self.is("heading") && self.is("collapsible")
    }

    /// Draw what it looks like if that is different now.
    fn show(&mut self, list: Option<&List>, em: &mut Em) -> io::Result<()> {
        let look = self.look(list);
        if self.shown == look {
            return Ok(());
        }
        // What isn't there any more, such as `selected`, has to go.
        let is_gone = |old: &&Prop| !look.iter().any(|new| new.key() == old.key());
        let gone = self.shown.iter().filter(is_gone);
        let gone = gone.map(|old| Prop::remove(old.key().to_owned()));
        let new: Vec<Prop> = look.iter().cloned().chain(gone).collect();
        em.patch(self.kind(), &self.part("root"), &new)?;
        self.shown = look;
        Ok(())
    }

    fn kind(&self) -> &'static str {
        if self.is_native { "native" } else { "view" }
    }

    /// What is different if it is selected, closed and so on
    fn look(&self, list: Option<&List>) -> Vec<Prop> {
        if !self.is_native {
            let mut look = vec![self.own_look(list)];
            let is_current = list.is_some_and(|l| l.current == Some(self.index));
            look.extend(is_current.then(|| Prop::flag("focus-mark")));
            return look;
        }
        let is_selected = list.is_some_and(|l| !l.is_alone && l.selected.contains(self.index));
        let height = match (self.is("heading"), self.get("label"), self.get("detail")) {
            (true, "", _) if !self.can_close() => "h-3",
            (_, _, "") => "h-item",
            // Nothing in there is as high as its two lines.
            _ => "h-11",
        };
        let shown = if self.is_hidden { "hidden" } else { "flex" };
        // The colors of what the app has in it
        let inside = match is_selected && !self.is("editing") {
            true => "skin-side-item-selected-inside",
            false => "",
        };
        let look = format!(
            "{shown} relative w-full shrink-0 flex-row items-center px-side-item gap-group {height} {inside} {BAND}"
        );
        let mut all = vec![class(look)];
        let is_closed = self.is_closed && self.can_close();
        for (name, is_so) in [("selected", is_selected), ("collapsed", is_closed)] {
            all.extend(is_so.then(|| Prop::flag(name)));
        }
        all
    }

    /// What the platform draws, which only the app changes
    fn native_props(&self) -> Vec<Prop> {
        let mut all = vec![
            Prop::val("widget", ITEM),
            Prop::val("index", self.index.to_string()),
        ];
        for name in ["label", "detail", "icon", "count", "badge", "level"] {
            let value = self.get(name);
            all.extend((!value.is_empty()).then(|| Prop::val(name, value.to_owned())));
        }
        for name in [
            "heading",
            "collapsible",
            "disabled",
            "highlighted",
            "editing",
        ] {
            all.extend(self.is(name).then(|| Prop::flag(name)));
        }
        all.extend(self.drawn_icon.map(|_| Prop::flag(native::DRAWN)));
        all
    }

    fn own_look(&self, list: Option<&List>) -> Prop {
        let row = "relative w-full shrink-0 flex-row items-center px-side-item";
        let is_tree = list.is_some_and(List::is_tree);
        let band = if is_tree { "" } else { BAND };
        let shown = if self.is_hidden { "hidden" } else { "flex" };
        if self.is("heading") && self.get("label").is_empty() && !self.can_close() {
            // Only space between two groups
            return class(format!("{shown} {row} h-3 vertical-ui:hidden"));
        }
        if self.is("heading") {
            // There is some space between a group and the one before it.
            let above = if self.index == 0 {
                ""
            } else {
                "horizontal-ui:mt-2"
            };
            return class(format!("{shown} {row} h-item gap-1.5 {above} {band}"));
        }
        let height = match self.get("detail") {
            "" if is_tree => "h-item",
            _ if is_tree => "min-h-item py-1",
            "" => "horizontal-ui:h-item",
            _ => "horizontal-ui:min-h-item py-1 vertical-ui:w-11",
        };
        let is_selected = list.is_some_and(|l| !l.is_alone && l.selected.contains(self.index));
        let selected = match is_selected && !self.is("editing") {
            true => "skin-side-item-selected",
            false => "",
        };
        let over = match self.is("highlighted") {
            true => "bg-highlight",
            false => "",
        };
        let faint = if self.is("disabled") {
            "opacity-50"
        } else {
            ""
        };
        class(format!(
            "{shown} {row} gap-group skin-side-item {selected} {over} {faint} {band} {height}"
        ))
    }

    /// Which way the arrow of a heading points
    fn arrow(&self) -> Prop {
        let turn = match self.is_closed {
            true => "-rotate-45 rtl:rotate-135",
            false => "rotate-45 -translate-y-[1px]",
        };
        class(format!(
            "w-[5px] h-[5px] shrink-0 pointer-events-none border-r-[1.5px] border-b-[1.5px] \
             border-fg-faint {turn}"
        ))
    }

    /// What it wants to hear about
    fn events(&self, is_draggable: bool) -> Prop {
        let events = match is_draggable && !self.is("heading") {
            true => "pointerdown, pointermove, pointerup, pointercancel, dblclick",
            false => match phone::is_on(&self.props) {
                true => "pointerdown, pointerup, pointercancel, dblclick",
                false => "pointerdown, dblclick",
            },
        };
        Prop::val("events", events)
    }

    fn draw(&self, em: &mut Em, list: Option<&List>) -> io::Result<()> {
        let is_draggable = list.is_some_and(|l| is_set(&l.props, "draggable"));
        let mut root = self.look(list);
        root.push(self.events(is_draggable));
        if self.is_native {
            root.extend(self.native_props());
        }
        root.extend((is_draggable && !self.is("heading")).then(|| Prop::flag("draggable")));
        let label = self.get("label");
        if self.is("heading") && self.index > 0 {
            // In bands, a group begins with a new one, below a line.
            let line = class("hidden vertical-ui:flex w-full h-px shrink-0 bg-line");
            em.upsert("view", &self.part("line"), &[line])?;
        }
        if !label.is_empty() {
            root.push(Prop::val("aria-label", label.to_owned()));
        }
        em.upsert_with(self.kind(), &self.part("root"), &root, |em| {
            if self.is("heading") && self.is_native {
                self.draw_box(em, "label", "flex-1 min-w-0 h-full", |_| Ok(()))?;
                em.slot_push("end")?;
                return em.pop();
            }
            if self.is("heading") {
                let look = "text-xs font-semibold text-fg-muted truncate pointer-events-none";
                text(em, &self.part("label"), label, look)?;
                if self.can_close() {
                    em.upsert("view", &self.part("arrow"), &[self.arrow()])?;
                }
                em.slot_push("end")?;
                return em.pop();
            }
            self.draw_row(em, label)
        })
    }

    /// Where the platform draws something itself, unless the app has put something there
    fn draw_box(
        &self,
        em: &mut Em,
        name: &'static str,
        look: &str,
        inside: impl FnOnce(&mut Em) -> io::Result<()>,
    ) -> io::Result<()> {
        let look = format!("flex flex-row items-center pointer-events-none {look}");
        let props = [class(look), Prop::val("slot", name)];
        em.upsert_with("view", &self.part(&format!("box-{name}")), &props, inside)
    }

    /// What is around the label, which has the space that the one in the second language leaves, or comes first
    fn texts_look(&self) -> Prop {
        let second = second::of(Kind::Sidebar, self.get("second"), self.get("label"));
        let space = match second {
            Some(_) => "grow shrink-0 max-w-full",
            None => "flex-1 vertical-ui:flex-auto min-w-0",
        };
        class(format!("{space} flex flex-col pointer-events-none"))
    }

    fn draw_row(&self, em: &mut Em, label: &str) -> io::Result<()> {
        // What the app has there is below the rest, but gets the pointer first.
        em.slot_push("_")?;
        em.pop()?;
        if let Some(level) = self.props.get("level").and_then(|l| number(l)) {
            let props = [
                class("shrink-0"),
                Prop::val(
                    "width",
                    format!("{}", (level.clamp(0.0, 20.0) * 14.0).round()),
                ),
            ];
            em.upsert("view", &self.part("level"), &props)?;
        }
        if self.is_native {
            let has_icon = !self.get("icon").is_empty();
            let icon = if has_icon {
                "min-w-[18px] h-[18px]"
            } else {
                ""
            };
            self.draw_box(
                em,
                "start",
                &format!("shrink-0 justify-center {icon}"),
                |em| {
                    // What the app has there counts more.
                    em.slot_push("start")?;
                    self.draw_icon(em)?;
                    em.pop()
                },
            )?;
            self.draw_box(em, "label", "flex-1 min-w-0 self-stretch", |em| {
                em.slot_push("label")?;
                em.pop()
            })?;
            return self.draw_end(em);
        }
        em.slot_push("start")?;
        if !self.get("icon").is_empty() {
            let props = [
                Prop::val("name", self.get("icon").to_owned()),
                Prop::val("size", "18"),
                class("shrink-0 pointer-events-none"),
            ];
            em.upsert("icon", &self.part("icon"), &props)?;
        }
        em.pop()?;
        em.slot_push("label")?;
        let look = [self.texts_look()];
        em.upsert_with("view", &self.part("texts"), &look, |em| {
            text(
                em,
                &self.part("label"),
                label,
                "text-sm truncate skin-side-item-label",
            )?;
            match self.get("detail") {
                "" => Ok(()),
                detail => {
                    let look = "text-xs text-fg-muted truncate";
                    text(em, &self.part("detail"), detail, look)
                }
            }
        })?;
        em.pop()?;
        if second::is_on() {
            draw_second(
                em,
                &self.part("second"),
                Kind::Sidebar,
                self.get("second"),
                label,
            )?;
        }
        if !self.get("count").is_empty() {
            let look = "text-xs text-fg-muted shrink-0 pointer-events-none";
            text(em, &self.part("count"), self.get("count"), look)?;
        }
        if !self.get("badge").is_empty() {
            let look = "h-4 min-w-4 px-1 rounded-full bg-accent shrink-0 flex items-center \
                        justify-center pointer-events-none";
            em.upsert_with("view", &self.part("badge"), &[class(look)], |em| {
                let look = "text-xs text-on-accent";
                text(em, &self.part("badge-text"), self.get("badge"), look)
            })?;
        }
        self.draw_end(em)
    }

    /// Ours, if the platform has none
    fn draw_icon(&self, em: &mut Em) -> io::Result<()> {
        let Some(size) = self.drawn_icon.filter(|_| !self.get("icon").is_empty()) else {
            return Ok(());
        };
        let props = [
            Prop::val("name", self.get("icon").to_owned()),
            Prop::val("size", size.to_string()),
        ];
        em.upsert("icon", &self.part("icon"), &props)
    }

    /// What the app has at the end of a row, and the button for its `action`
    fn draw_end(&self, em: &mut Em) -> io::Result<()> {
        em.slot_push("end")?;
        em.pop()?;
        if self.get("action").is_empty() {
            return Ok(());
        }
        let props = [
            Prop::val("icon", self.get("action-icon").to_owned()),
            Prop::val("label", self.get("action").to_owned()),
            Prop::val("variant", "ghost"),
            Prop::val("size", "sm"),
            class("shrink-0"),
        ];
        em.upsert("button", &self.part("action"), &props)
    }
}

impl Sources {
    pub fn is_ours(kind: &str) -> bool {
        matches!(kind, LIST | ITEM)
    }

    pub fn expand(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        seq: u64,
        id: &str,
        props: HashMap<String, String>,
    ) -> io::Result<()> {
        let prefix = expansion_prefix(id);
        self.prefixes.insert(prefix.clone(), id.to_owned());
        if props.get("kind").is_some_and(|k| k == ITEM) {
            return self.expand_item(out, seq, id, prefix, props);
        }
        let list = self.lists.entry(id.to_owned()).or_insert_with(|| List {
            prefix,
            props: HashMap::new(),
            selected: Ranges::default(),
            is_alone: false,
            is_native: false,
            current: None,
            asked: 0,
            pressed: None,
            touched: None,
            width: 0.0,
        });
        // The app only decides about it when it says something new.
        let is_new = list.props.get("selected") != props.get("selected");
        list.props = props;
        list.is_native = self.native.has(LIST) && self.native.has(ITEM);
        if is_new {
            let selected = list.props.get("selected").cloned().unwrap_or_default();
            list.select(&selected);
        }
        frame(&mut *out, |em| {
            let mut inside = Em::new(Vec::new());
            list.draw(&mut inside)?;
            em.expanded_with(seq, |em| em.raw(&inside.into_inner()))
        })?;
        // Those who are used to a `list-view` wait until someone wants the items.
        let count = list.count();
        if count != list.asked {
            list.asked = count;
            if let Some(last) = count.checked_sub(1) {
                let range = [Prop::val("first", "0"), Prop::val("last", last.to_string())];
                let seq = daemon.next_seq("range");
                frame(&mut *out, |em| em.event("range", seq, id, &range))?;
            }
        }
        self.refresh(out, id)
    }

    fn expand_item(
        &mut self,
        out: Out,
        seq: u64,
        id: &str,
        prefix: String,
        props: HashMap<String, String>,
    ) -> io::Result<()> {
        let old = self.items.remove(id);
        let was_told = old.as_ref().is_some_and(|i| i.is("collapsed"));
        let is_told = is_set(&props, "collapsed");
        let mut item = Item {
            list: props.get("in").cloned().unwrap_or_default(),
            prefix,
            index: props.get("index").and_then(|i| i.parse().ok()).unwrap_or(0),
            props,
            is_closed: match &old {
                Some(old) if was_told == is_told => old.is_closed,
                _ => is_told,
            },
            is_hidden: old.is_some_and(|i| i.is_hidden),
            shown: Vec::new(),
            is_native: self.native.has(ITEM),
            drawn_icon: None,
        };
        let list = self.lists.get(&item.list);
        item.shown = item.look(list);
        frame(&mut *out, |em| {
            let mut inside = Em::new(Vec::new());
            item.draw(&mut inside, list)?;
            em.expanded_with(seq, |em| em.raw(&inside.into_inner()))
        })?;
        let list = item.list.clone();
        self.items.insert(id.to_owned(), item);
        self.hide(out, &list)
    }

    /// Headings of a list, and whether they are closed
    fn headings(&self, list: &str) -> BTreeMap<usize, bool> {
        let all = self.items.values().filter(|i| i.list == list);
        let all = all.filter(|i| i.is("heading"));
        all.map(|i| (i.index, i.is_closed && i.can_close()))
            .collect()
    }

    /// Hide what is below headings that are closed.
    fn hide(&mut self, out: Out, id: &str) -> io::Result<()> {
        let headings = self.headings(id);
        let list = self.lists.get(id);
        let items = self.items.values_mut().filter(|i| i.list == id);
        frame(out, |em| {
            for item in items {
                let above = headings.range(..item.index).next_back();
                let is_hidden = !item.is("heading") && above.is_some_and(|(_, closed)| *closed);
                if item.is_hidden != is_hidden {
                    item.is_hidden = is_hidden;
                    item.show(list, em)?;
                }
            }
            Ok(())
        })
    }

    /// These are a page of their own on a phone, so what is selected in them isn't next to them.
    pub fn set_alone(&mut self, out: Out, alone: HashSet<String>) -> io::Result<()> {
        let mut changed = Vec::new();
        for (id, list) in &mut self.lists {
            let is_alone = alone.contains(id);
            if list.is_alone != is_alone {
                list.is_alone = is_alone;
                changed.push(id.clone());
            }
        }
        changed
            .iter()
            .try_for_each(|id| self.refresh(&mut *out, id))
    }

    /// Show what is selected now.
    fn refresh(&mut self, out: Out, id: &str) -> io::Result<()> {
        let list = self.lists.get(id);
        let mut items = self.items.values_mut().filter(|i| i.list == id);
        frame(out, |em| {
            if let Some(list) = list.filter(|l| l.is_native) {
                em.patch("native", &list.root(), &list.native_state())?;
            }
            items.try_for_each(|item| item.show(list, em))
        })
    }

    pub fn is_empty(&self) -> bool {
        self.lists.is_empty() && self.items.is_empty()
    }

    /// Others may draw them from now on.
    pub fn set_native(&mut self, native: &Native) {
        self.native = native.clone();
    }

    /// The list or item that an object of an expansion belongs to, and which part of it that is
    pub fn owner_of(&self, part: &str) -> Option<(String, String)> {
        let part = part.rsplit(':').next().unwrap_or(part);
        let (prefix, part) = part.rsplit_once('-')?;
        let owner = self.prefixes.get(prefix)?;
        matches!(part, "root" | "action").then(|| (owner.clone(), part.to_owned()))
    }

    /// Those that can be chosen, in their order
    fn stops(&self, list: &str) -> Vec<usize> {
        let all = self.items.values().filter(|i| i.list == list);
        let all = all.filter(|i| !i.is_hidden && !i.is("heading") && !i.is("disabled"));
        let mut all: Vec<usize> = all.map(|i| i.index).collect();
        all.sort_unstable();
        all
    }

    /// Labels have another second language now, or none.
    pub fn show_second(&self, out: Out) -> io::Result<()> {
        let mut items = self.items.values();
        frame(out, |em| {
            items.try_for_each(|i| match second::is_on() {
                _ if i.is_native || i.is("heading") => Ok(()),
                true => em.patch_with(i.kind(), &i.part("root"), &[], |em| {
                    em.patch("view", &i.part("texts"), &[i.texts_look()])?;
                    draw_second(
                        em,
                        &i.part("second"),
                        Kind::Sidebar,
                        i.get("second"),
                        i.get("label"),
                    )
                }),
                false => {
                    em.patch("view", &i.part("texts"), &[i.texts_look()])?;
                    em.destroy("text", &i.part("second"))
                }
            })
        })
    }

    pub fn set_vertical(&mut self, is_vertical: bool) {
        self.is_vertical = is_vertical;
    }

    /// A scroll-view has this width, and it may be the one of a list.
    pub fn resized(&mut self, view: &str, width: f64) {
        let prefix = view
            .rsplit(':')
            .next()
            .and_then(|v| v.strip_suffix("-scroll"));
        let list = prefix.and_then(|p| self.prefixes.get(p));
        if let Some(list) = list.and_then(|id| self.lists.get_mut(id)) {
            list.width = width;
        }
    }

    fn reveal(&self, out: Out, list: &str, index: usize) -> io::Result<()> {
        let mut all = self.items.values();
        let Some(item) = all.find(|i| i.list == list && i.index == index) else {
            return Ok(());
        };
        frame(out, |em| em.message("reveal", &item.part("root"), &[]))
    }

    fn choose(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        id: &str,
        index: usize,
        seat: Option<Prop>,
    ) -> io::Result<()> {
        if let Some(list) = self.lists.get_mut(id) {
            list.select(&index.to_string());
        }
        let mut props = vec![
            Prop::val("selected", index.to_string()),
            Prop::val("current", index.to_string()),
        ];
        props.extend(seat);
        let seq = daemon.next_seq("select");
        frame(&mut *out, |em| em.event("select", seq, id, &props))?;
        self.chosen = Some(id.to_owned());
        self.refresh(out, id)
    }

    /// The list in which someone has chosen something since the last time
    pub fn take_chosen(&mut self) -> Option<String> {
        self.chosen.take()
    }

    /// The list of a `navigation-view`: the one that it names, one directly in it, or else the only one of
    /// its app.
    pub fn list_of(&self, view: &str, name: Option<&str>) -> Option<&str> {
        let app = view.split_once(':').map_or("", |(app, _)| app);
        let is_of_app = |id: &&String| id.split_once(':').is_some_and(|(a, _)| a == app);
        if let Some(name) = name.filter(|n| !n.is_empty()) {
            let id = format!("{app}:{name}");
            return self.lists.get_key_value(&id).map(|(id, _)| id.as_str());
        }
        let is_in = |l: &List| l.props.get("in").is_some_and(|i| i == view);
        if let Some((id, _)) = self.lists.iter().find(|(_, l)| is_in(l)) {
            return Some(id);
        }
        let mut all = self.lists.keys().filter(is_of_app);
        let only = all.next().filter(|_| all.next().is_none())?;
        Some(only)
    }

    /// What one can choose in a list, for tabs. There are none if something has no name.
    pub fn entries(&self, id: &str) -> Option<Entries> {
        let list = self.lists.get(id)?;
        let mut items: Vec<&Item> = self.items.values().filter(|i| i.list == id).collect();
        items.sort_unstable_by_key(|i| i.index);
        let is_complete = !items.is_empty() && items.len() >= list.count();
        items.retain(|i| !i.is("heading"));
        let is_inside = |i: &Item| i.props.get("level").and_then(|l| number(l)) > Some(0.0);
        let (others, own): (Vec<&Item>, Vec<&Item>) = items
            .into_iter()
            .partition(|i| is_inside(i) || i.is("disabled"));
        if own.iter().any(|i| i.get("label").is_empty()) {
            return None;
        }
        let entry = |item: &Item| Entry {
            index: item.index,
            label: item.get("label").to_owned(),
            icon: item.get("icon").to_owned(),
            badge: item.get("badge").to_owned(),
            count: item.get("count").to_owned(),
        };
        Some(Entries {
            list: id.to_owned(),
            all: own.into_iter().map(entry).collect(),
            has_others: !others.is_empty(),
            is_complete,
            selected: list.current,
        })
    }

    /// Choose something with a tab. For the app, that is the same as in the list.
    pub fn choose_for(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        id: &str,
        index: usize,
        props: &[Prop],
    ) -> io::Result<()> {
        let seat = get(props, "seat").map(|s| Prop::val("seat", s.to_owned()));
        self.choose(out, daemon, id, index, seat)
    }

    pub fn on_event(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        kind: &str,
        (owner, part): &(String, String),
        props: &[Prop],
    ) -> io::Result<Answer> {
        let seat = get(props, "seat").map(|s| Prop::val("seat", s.to_owned()));
        let is_primary = get(props, "button").unwrap_or("0") == "0";
        if self.lists.contains_key(owner) {
            // A list of the platform can also say by itself what someone has chosen.
            let index = get(props, "index").and_then(|i| i.parse().ok());
            if let (Some(index), "select" | "open") = (index, kind) {
                match kind {
                    "select" => self.choose(out, daemon, owner, index, seat)?,
                    _ => open(out, daemon, owner, index, seat)?,
                }
                return Ok(true.into());
            }
            return self.on_key(out, daemon, kind, owner, props, seat);
        }
        let Some(item) = self.items.get_mut(owner) else {
            return Ok(false.into());
        };
        let (id, index) = (item.list.clone(), item.index);
        let is_on_phone = phone::is_on(&item.props);
        if (kind, part.as_str()) == ("press", "action") {
            let seq = daemon.next_seq("press");
            let asked = byo_kit::opening::asked_by(props);
            frame(out, |em| em.event("press", seq, owner, &asked))?;
            return Ok(true.into());
        }
        if kind == "no-icon" {
            let size = native::size_of_missing(props);
            if item.drawn_icon != Some(size) {
                item.drawn_icon = Some(size);
                let root = item.part("root");
                frame(out, |em| {
                    em.patch(item.kind(), &root, &[Prop::flag(native::DRAWN)])?;
                    let start = item.part("box-start");
                    em.patch_with("view", &start, &[], |em| {
                        em.slot_push("start")?;
                        item.draw_icon(em)?;
                        em.pop()
                    })
                })?;
            }
            return Ok(true.into());
        }
        if item.is("disabled") {
            return Ok(false.into());
        }
        if item.is("heading") {
            if kind != "pointerdown" || !is_primary || !item.can_close() {
                return Ok(false.into());
            }
            item.is_closed = !item.is_closed;
            let mut change = vec![Prop::val("collapsed", item.is_closed.to_string())];
            change.extend(seat);
            let seq = daemon.next_seq("change");
            frame(&mut *out, |em| {
                match item.is_native {
                    true => item.show(None, em)?,
                    false => em.patch("view", &item.part("arrow"), &[item.arrow()])?,
                }
                em.event("change", seq, owner, &change)
            })?;
            self.hide(out, &id)?;
            return Ok(true.into());
        }
        let Some(list) = self.lists.get_mut(&id) else {
            return Ok(false.into());
        };
        match kind {
            // What the others do is up to the app, but it is about this item then.
            "pointerdown" if !is_primary => {
                list.touched = None;
                if !list.selected.contains(index) {
                    self.choose(out, daemon, &id, index, seat)?;
                }
                return Ok(false.into());
            }
            "pointerdown" if is_on_phone => list.touched = Some(index),
            "pointerup" if is_on_phone => {
                if list.touched.take() == Some(index) {
                    self.choose(out, daemon, &id, index, seat)?;
                }
            }
            "pointercancel" => list.touched = None,
            "pointerdown" => {
                let is_draggable = is_set(&list.props, "draggable");
                list.pressed = is_draggable.then(|| (index, place(props)));
                // Also if it is chosen already: where there is only the sidebar, that leads back to it.
                self.choose(out, daemon, &id, index, seat)?;
                return Ok(Answer {
                    handled: true,
                    captures: is_draggable,
                    action: None,
                });
            }
            "pointermove" => {
                let Some((_, (x, y))) = list.pressed else {
                    return Ok(false.into());
                };
                let now = place(props);
                if (now.0 - x).hypot(now.1 - y) >= FAR {
                    list.pressed = None;
                    let mut drag = vec![Prop::val("index", index.to_string())];
                    drag.extend(seat);
                    let seq = daemon.next_seq("dragstart");
                    frame(out, |em| em.event("dragstart", seq, &id, &drag))?;
                }
            }
            "pointerup" | "lostpointercapture" => list.pressed = None,
            "dblclick" => open(out, daemon, &id, index, seat)?,
            _ => return Ok(false.into()),
        }
        Ok(true.into())
    }

    fn on_key(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        kind: &str,
        id: &str,
        props: &[Prop],
        seat: Option<Prop>,
    ) -> io::Result<Answer> {
        let has = |name: &str| props.iter().any(|p| p.key() == name);
        let has_mods = ["mod-ctrl", "mod-meta", "mod-alt"].into_iter().any(has);
        // Something in an item could have the focus, such as a field for a new name.
        let target = get(props, "target").unwrap_or_default();
        let target = target.rsplit(':').next().unwrap_or(target);
        let is_inside = !target.is_empty() && target != format!("{}-root", expansion_prefix(id));
        if kind != "keydown" || has_mods || is_inside {
            return Ok(false.into());
        }
        let current = self.lists.get(id).and_then(|l| l.current);
        let key = get(props, "key").unwrap_or_default();
        if key == "Enter" {
            return match current {
                Some(index) => open(out, daemon, id, index, seat).map(|()| true.into()),
                None => Ok(false.into()),
            };
        }
        let stops = self.stops(id);
        let is_tree = self.lists.get(id).is_some_and(List::is_tree);
        let index = match self.is_vertical && !is_tree {
            true => {
                let groups: Vec<usize> = self.headings(id).into_keys().collect();
                let width = self.lists.get(id).map_or(0.0, |l| l.width);
                // That is how much an item has without a theme, with the space around all of them.
                let columns = ((width - 12.0) / 30.0).floor().max(1.0) as usize;
                step_in_bands(&stops, &groups, columns, current, key)
            }
            false => step(&stops, current, key),
        };
        let Some(index) = index else {
            return Ok(false.into());
        };
        // At an end, a controller goes on to what is next to the list.
        if current == Some(index) && has("directional") && key.starts_with("Arrow") {
            return Ok(false.into());
        }
        if current != Some(index) {
            self.choose(&mut *out, daemon, id, index, seat)?;
        }
        self.reveal(out, id, index)?;
        Ok(true.into())
    }

    /// `.select`, `.reveal` and `.focus`. Returns whether it is one of ours.
    pub fn message(&mut self, out: Out, kind: &str, id: &str, props: &[Prop]) -> io::Result<bool> {
        let Some(list) = self.lists.get_mut(id) else {
            return Ok(false);
        };
        let index = match kind {
            "focus" => {
                let root = format!("{}-root", list.prefix);
                frame(out, |em| em.message("focus", &root, props))?;
                return Ok(true);
            }
            "select" => {
                list.select(get(props, "selected").unwrap_or_default());
                list.current
            }
            _ => get(props, "index").and_then(|i| i.parse().ok()),
        };
        self.refresh(&mut *out, id)?;
        if let Some(index) = index {
            self.reveal(out, id, index)?;
        }
        Ok(true)
    }

    /// Returns whether it was one of ours.
    pub fn destroy(&mut self, id: &str) -> bool {
        let is_ours = self.lists.remove(id).is_some() || self.items.remove(id).is_some();
        if is_ours {
            self.prefixes.remove(&expansion_prefix(id));
        }
        is_ours
    }
}

impl List {
    fn select(&mut self, selected: &str) {
        // An item can come after the count that it belongs to, so nothing is left out.
        self.selected = Ranges::parse(selected, usize::MAX);
        let first = selected.split([' ', ',', '-']).find(|p| !p.is_empty());
        self.current = first.and_then(|f| f.parse().ok());
    }
}

/// Double-clicked, or Enter
fn open(
    out: Out,
    daemon: &mut Daemon,
    id: &str,
    index: usize,
    seat: Option<Prop>,
) -> io::Result<()> {
    let mut props = vec![Prop::val("index", index.to_string())];
    props.extend(seat);
    let seq = daemon.next_seq("open");
    frame(out, |em| em.event("open", seq, id, &props))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_in_bands() {
        // Two without a heading, then a group with five in three bands of two, as its heading is the first one
        let (stops, groups) = ([0, 1, 3, 4, 5, 6, 7], [2]);
        let go = |at, key| step_in_bands(&stops, &groups, 2, Some(at), key);
        assert_eq!(go(0, "ArrowRight"), Some(1));
        assert_eq!(go(1, "ArrowRight"), Some(3));
        assert_eq!(go(0, "ArrowDown"), Some(3));
        assert_eq!(go(3, "ArrowDown"), Some(5));
        assert_eq!(go(5, "ArrowUp"), Some(3));
        assert_eq!(go(4, "ArrowDown"), Some(6));
        assert_eq!(go(7, "ArrowDown"), Some(7));
        assert_eq!(go(1, "ArrowUp"), Some(1));
        assert_eq!(go(4, "Home"), Some(0));
        assert_eq!(
            step_in_bands(&stops, &groups, 2, None, "ArrowDown"),
            Some(0)
        );
    }

    #[test]
    fn keys_only_stop_where_something_is() {
        let stops = [1, 2, 5];
        assert_eq!(step(&stops, None, "ArrowDown"), Some(1));
        assert_eq!(step(&stops, Some(2), "ArrowDown"), Some(5));
        assert_eq!(step(&stops, Some(5), "ArrowDown"), Some(5));
        assert_eq!(step(&stops, Some(5), "ArrowUp"), Some(2));
        assert_eq!(step(&stops, Some(1), "ArrowUp"), Some(1));
        assert_eq!(step(&stops, Some(1), "End"), Some(5));
        assert_eq!(step(&stops, Some(1), "a"), None);
        assert_eq!(step(&[], None, "ArrowDown"), None);
    }
}

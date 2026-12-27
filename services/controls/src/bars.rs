//! Toolbars: what is in one, what someone has made of it, and where there is space for it. See
//! `TOOLBARS.md`. The window to change one is in `customize.rs`.
//!
//! The things in a toolbar are ordinary children of it, made by the app. This only gives each an
//! `order`, or hides it, so they can be in another order than the app has them in.

use std::collections::{HashMap, HashSet};
use std::io::{self, Write};

use byo::emitter::Emitter;
use byo::protocol::Prop;

use crate::customize::Dialog;
use crate::menus::{self, Title};
use crate::phone;
use crate::state::{Daemon, expansion_prefix, number};
use crate::toolbar::{self, SOLID, Spot};

pub type Out<'a> = &'a mut dyn Write;
pub type Em = Emitter<Vec<u8>>;

/// Those that there can be any number of, and what they are called
pub const COMMON: [(&str, &str); 3] = [
    ("space", "Space"),
    ("flexible-space", "Flexible Space"),
    ("separator", "Separator"),
];

/// Between two things, as in the classes of the row
const GAP: f64 = 8.0;

/// What the button for all that has no space needs. On a phone, it is larger, as all are.
fn more() -> f64 {
    GAP + if phone::is_on() { 38.0 } else { 32.0 }
}

/// For things without a `min-width` that get smaller by themselves. On a phone, others go sooner, so that one
/// can still read a title.
fn least() -> f64 {
    if phone::is_on() { 120.0 } else { 48.0 }
}

/// One thing in a toolbar
#[derive(Debug)]
pub struct Item {
    pub id: String,
    pub kind: String,
    pub props: HashMap<String, String>,
    width: f64,
    /// Where it is, as it was sent: its order, and whether it is hidden
    place: Place,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Place {
    pub order: Option<usize>,
    pub is_hidden: bool,
    /// Someone drags it, so there is only the space for it.
    pub is_held: bool,
    /// Its toolbar is being changed.
    pub is_open: bool,
}

impl Place {
    pub fn props(self) -> Vec<Prop> {
        vec![match self.order {
            Some(order) => Prop::val("order", order.to_string()),
            None => Prop::remove("order"),
        }]
    }
}

impl Item {
    pub fn is(&self, name: &str) -> bool {
        self.props.get(name).is_some_and(|v| v != "false")
    }

    pub fn get(&self, name: &str) -> &str {
        self.props.get(name).map_or("", String::as_str)
    }

    /// What it is saved as
    pub fn name(&self) -> &str {
        match (self.kind.as_str(), self.is("flexible")) {
            ("toolbar-space", true) => "flexible-space",
            ("toolbar-space", false) => "space",
            ("toolbar-separator", _) => "separator",
            _ => match self.get("name") {
                "" => self.id.rsplit(':').next().unwrap_or(&self.id),
                name => name,
            },
        }
    }

    fn is_common(&self) -> bool {
        is_common(self.name())
    }

    fn part(&self) -> String {
        format!("{}-root", expansion_prefix(&self.id))
    }

    /// The view of a kind that is only for toolbars
    fn look(&self) -> Vec<Prop> {
        let own = self.get("class");
        let class = match self.name() {
            name if is_common(name) => common_class(name, self.place.is_open).to_owned(),
            _ if self.is("flexible") => format!("flex-row items-center flex-1 min-w-0 {own}"),
            _ => format!("flex-row items-center shrink-0 {own}"),
        };
        let class = match self.place.is_hidden {
            true => "hidden".to_owned(),
            false if self.place.is_held => format!("{class} opacity-0"),
            false => class,
        };
        let mut props = vec![Prop::val("class", class), Prop::val("events", "resize")];
        props.extend(self.place.props());
        props
    }

    /// How much space it needs, if that is known
    fn needs(&self) -> f64 {
        match self.name() {
            "flexible-space" => 0.0,
            "space" => 16.0,
            "separator" => 1.0,
            _ if self.is("flexible") => number(self.get("min-width")).unwrap_or_else(least),
            _ => self.width,
        }
    }
}

/// What a `navigation-view` has at the start of a toolbar while there is only space for one of its pages
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Head {
    /// The view that the button to go back is about, if there is something to go back to
    pub back: Option<String>,
    pub title: String,
}

impl Head {
    /// How much space the title needs. A long one is cut off before all buttons are gone.
    fn needs(&self) -> f64 {
        match self.title.chars().count() {
            0 => 0.0,
            count => (count as f64 * 9.0 + 8.0).min(if phone::is_on() { 120.0 } else { 100.0 }),
        }
    }
}

/// Those that aren't seen usually are while a toolbar is changed.
fn common_class(name: &str, is_open: bool) -> &'static str {
    match (name, is_open) {
        ("flexible-space", false) => "flex-1 h-px",
        ("flexible-space", true) => {
            "flex-1 min-w-4 h-tool rounded-lg border border-dashed border-line-strong"
        }
        ("space", false) => "w-4 h-px shrink-0",
        ("space", true) => "w-4 h-tool shrink-0 rounded-md border border-dashed border-line-strong",
        _ => "w-px h-5 shrink-0 skin-separator",
    }
}

pub fn is_common(name: &str) -> bool {
    COMMON.iter().any(|c| c.0 == name)
}

#[derive(Debug)]
pub struct Bar {
    pub prefix: String,
    pub props: HashMap<String, String>,
    /// In the order in which they came, which is that of the app at first
    pub items: Vec<Item>,
    /// Of the row, with the button for more if there is one
    width: f64,
    /// How many spaces and lines there are that the app doesn't have
    extras: Vec<String>,
    extra_widths: Vec<f64>,
    /// The names of those that there is no space for
    pub over: HashSet<String>,
    is_open: bool,
    /// There is a button for more.
    has_more: bool,
    /// The menus of the app are behind it, too, as on a phone.
    has_menus: bool,
    menu: Option<&'static str>,
    head: Head,
    /// Something else in it takes the space that is left, so the title doesn't.
    has_flexible: bool,
}

impl Bar {
    pub fn get(&self, name: &str) -> &str {
        self.props.get(name).map_or("", String::as_str)
    }

    pub fn part(&self, name: &str) -> String {
        format!("{}-{name}", self.prefix)
    }

    fn is_solid(&self) -> bool {
        self.props.get(SOLID).is_some_and(|v| v != "false")
    }

    pub fn item(&self, name: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.name() == name)
    }

    /// What is in it as the app wants it
    pub fn usual(&self) -> Vec<String> {
        let items = self.items.iter().filter(|i| !i.is("hidden"));
        items.map(|i| i.name().to_owned()).collect()
    }

    /// What is in it, by name
    pub fn shown(&self, custom: Option<&Custom>) -> Vec<String> {
        let Some(custom) = custom else {
            return self.usual();
        };
        let is_there = |name: &&String| is_common(name) || self.item(name).is_some();
        let mut shown: Vec<String> = custom.shown.iter().filter(is_there).cloned().collect();
        // What a newer version of the app has, or can't be without, goes to where the app has it.
        let mut last = None;
        for item in self.items.iter().filter(|i| !i.is_common()) {
            let name = item.name().to_owned();
            if let Some(at) = shown.iter().position(|s| *s == name) {
                last = Some(at);
                continue;
            }
            let is_new = !custom.out.contains(&name) && !item.is("hidden");
            if is_new || item.is("always") {
                let at = last.map_or(0, |l| l + 1);
                shown.insert(at, name);
                last = Some(at);
            }
        }
        shown
    }

    /// Those that have to go for the rest to fit, the least important first, and of those the last.
    fn too_much(&self, shown: &[String]) -> HashSet<String> {
        let mut over = HashSet::new();
        if self.width <= 0.0 {
            return over;
        }
        let needs = |name: &String| match self.item(name) {
            Some(item) => item.needs(),
            None if name == "space" => 16.0,
            None => 1.0,
        };
        let title = (self.head.needs() > 0.0).then(|| self.head.needs());
        let sum = |over: &HashSet<String>| {
            let left = shown.iter().filter(|n| !over.contains(*n));
            let left: Vec<f64> = title.into_iter().chain(left.map(needs)).collect();
            left.iter().sum::<f64>() + GAP * left.len().saturating_sub(1) as f64
        };
        let all = self.width - if self.has_menus { more() } else { 0.0 };
        if sum(&over) <= all + 0.5 {
            return over;
        }
        let items = shown.iter().filter_map(|n| self.item(n)).enumerate();
        let mut items: Vec<_> = items
            .filter(|(_, i)| !i.is("always") && !i.is_common())
            .map(|(at, i)| (number(i.get("priority")).unwrap_or(0.0), at, i.name()))
            .collect();
        items.sort_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
        for (.., name) in items {
            if sum(&over) <= self.width - more() + 0.5 {
                break;
            }
            over.insert(name.to_owned());
        }
        over
    }

    /// The view of each thing that is shown, by its name
    pub fn views(&self, shown: &[String], is_custom: bool) -> Vec<Option<String>> {
        let mut extras = 0;
        let mut used: Vec<&str> = Vec::new();
        let view = |name: &String| {
            if is_custom && is_common(name) {
                extras += 1;
                return Some(self.part(&format!("ex{}", extras - 1)));
            }
            let mut items = self.items.iter().filter(|i| i.name() == name);
            let item = items.find(|i| !i.is_common() || !used.contains(&i.id.as_str()))?;
            used.push(&item.id);
            (!self.over.contains(name)).then(|| item.part())
        };
        shown.iter().map(view).collect()
    }

    /// Where something goes that is held at `x`, if it is `at` there now. It goes past others in the
    /// middle of them.
    pub fn place_at(&self, x: f64, shown: &[String], at: Option<usize>, is_custom: bool) -> usize {
        let views = self.views(shown, is_custom);
        let (mut left, mut place, mut others) = (0.0, 0, 0);
        for (n, view) in views.iter().enumerate() {
            let is_held = at == Some(n);
            if let Some(view) = view {
                let mut extras = self.extra_widths.iter().enumerate();
                let extra = extras.find(|(i, _)| *view == self.part(&format!("ex{i}")));
                let width = match extra {
                    Some((_, width)) => *width,
                    None => {
                        let item = self.items.iter().find(|i| i.part() == *view);
                        item.map_or(0.0, |i| i.width)
                    }
                };
                if !is_held && x > left + width / 2.0 {
                    place = others + 1;
                }
                left += width + GAP;
            }
            others += usize::from(!is_held);
        }
        place
    }

    fn row_props(&self) -> [Prop; 2] {
        let (class, events) = match self.is_open {
            // Things can be dropped above and below, too.
            true => ("h-full", "resize,dragover"),
            false => ("", "resize"),
        };
        let class = format!("flex-row flex-1 min-w-0 items-center gap-tool {class}");
        [Prop::val("class", class), Prop::val("events", events)]
    }

    /// Whether it is below everything else now
    fn is_at_bottom(&self) -> bool {
        phone::is_on() && self.get("place") == "bottom"
    }

    /// The classes that the app wants. Where it is at the bottom, those about the top aren't right.
    fn own_class(&self) -> String {
        let own = self.get("class");
        if !self.is_at_bottom() {
            return own.to_owned();
        }
        let is_about_place = |class: &&str| {
            let class = class.rsplit(':').next().unwrap_or(class);
            class.contains("safe") || class.starts_with("h-") || class.starts_with("min-h-")
        };
        let rest = own.split_whitespace().filter(|c| !is_about_place(c));
        let rest: Vec<&str> = rest.collect();
        format!(
            "{} w-full h-safe-bottom-offset-toolbar-sm pb-safe px-safe-or-3 border-t border-line-faint",
            rest.join(" ")
        )
    }

    fn root_props(&self) -> Vec<Prop> {
        let class = format!(
            "min-h-tool shrink-0 flex-row items-center gap-tool skin-toolbar {}",
            self.own_class()
        );
        let mut props = vec![
            Prop::val("class", class),
            Prop::val(
                "events",
                match self.is_open {
                    true => "pointerdown,dragover",
                    false => "pointerdown",
                },
            ),
            // Tab goes to one of the buttons, and arrows to the others.
            Prop::flag("focus-group"),
        ];
        // It is the last one of a column then.
        let order = self.is_at_bottom().then(|| Prop::val("order", "1000000"));
        props.extend(order);
        props
    }

    /// `held` is the order of the one that is dragged.
    fn draw_extras(
        &self,
        em: &mut Em,
        extras: &[(usize, &str)],
        held: Option<usize>,
    ) -> io::Result<()> {
        for (n, (order, name)) in extras.iter().enumerate() {
            let class = common_class(name, self.is_open);
            let faint = if held == Some(*order) {
                "opacity-0"
            } else {
                ""
            };
            let props = [
                Prop::val("class", format!("{class} {faint}")),
                Prop::val("events", "resize"),
                Prop::val("order", order.to_string()),
            ];
            em.upsert("view", &self.part(&format!("ex{n}")), &props)?;
        }
        Ok(())
    }

    /// Have the button to go back and the title at the start, or don't. `old` is what there was.
    fn draw_head(&self, em: &mut Em, old: &Head) -> io::Result<()> {
        // It is before everything else, whatever order that has.
        let first = || Prop::val("order", "-1");
        match (&self.head.back, &old.back) {
            (Some(_), None) => em.patch_with("view", &self.part("root"), &[], |em| {
                let place = [Prop::val("class", "shrink-0"), first()];
                em.upsert_with("view", &self.part("start"), &place, |em| {
                    let props = [
                        Prop::val("icon", "sf:chevron.left fd:go-previous"),
                        Prop::val("label", "Back"),
                        Prop::val("variant", "bubble"),
                        Prop::flag(toolbar::GOES_BACK),
                        Prop::val(SOLID, self.is_solid().to_string()),
                    ];
                    em.upsert("button", &self.part("goback"), &props)
                })
            })?,
            (None, Some(_)) => em.destroy("view", &self.part("start"))?,
            _ => {}
        }
        if self.head.title.is_empty() {
            return match old.title.is_empty() {
                true => Ok(()),
                false => em.destroy("text", &self.part("heading")),
            };
        }
        let room = match (self.is_open, self.has_flexible) {
            // While things are moved, only they are there.
            (true, _) => "hidden",
            (_, true) => "",
            _ => "flex-1",
        };
        let look = format!("min-w-0 px-1 text-sm font-semibold text-fg truncate {room}");
        let props = [
            Prop::val("content", self.head.title.clone()),
            Prop::val("class", look),
            first(),
        ];
        em.patch_with("view", &self.part("row"), &[], |em| {
            em.upsert("text", &self.part("heading"), &props)
        })
    }

    fn draw_more(&self, em: &mut Em) -> io::Result<()> {
        let props = [
            Prop::val(
                "icon",
                match phone::is_on() {
                    true => "sf:ellipsis fd:view-more-symbolic fd:open-menu",
                    false => "sf:chevron.right.2 fd:pan-end sf:ellipsis",
                },
            ),
            Prop::val("label", "More"),
            Prop::val("variant", "bubble"),
            Prop::val(SOLID, self.is_solid().to_string()),
        ];
        // Menus open next to views.
        let place = [
            Prop::val("class", "shrink-0"),
            Prop::val("order", "1000000"),
        ];
        em.upsert_with("view", &self.part("end"), &place, |em| {
            em.upsert("button", &self.part("more"), &props)
        })
    }
}

/// What someone has made of a toolbar
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Custom {
    pub shown: Vec<String>,
    /// Those that they don't want, as others may be new in the app
    pub out: Vec<String>,
}

impl Custom {
    fn parse(value: &str) -> Option<Self> {
        let mut custom = Self::default();
        for line in value.lines().filter(|l| !l.is_empty()) {
            match line.strip_prefix('-') {
                Some(name) => custom.out.push(name.to_owned()),
                None => custom.shown.push(line.to_owned()),
            }
        }
        (!custom.shown.is_empty() || !custom.out.is_empty()).then_some(custom)
    }

    fn write(&self) -> String {
        let out = self.out.iter().map(|n| format!("-{n}"));
        let all: Vec<_> = self.shown.iter().cloned().chain(out).collect();
        all.join("\n")
    }
}

/// All toolbars with a name have the same things in them.
#[derive(Debug)]
struct Saved {
    setting: String,
    custom: Option<Custom>,
}

/// How an event is answered
#[derive(Debug, Default, PartialEq)]
pub struct Answer {
    pub handled: bool,
    pub captures: bool,
    /// For something that is dragged over it
    pub action: Option<&'static str>,
}

impl From<bool> for Answer {
    fn from(handled: bool) -> Self {
        Self {
            handled,
            ..Self::default()
        }
    }
}

#[derive(Default)]
pub struct Bars {
    pub bars: HashMap<String, Bar>,
    /// Which toolbar something is in
    places: HashMap<String, String>,
    /// By the start of the IDs of their parts
    prefixes: HashMap<String, String>,
    /// The buttons in groups, in the order in which they came
    groups: HashMap<String, Vec<String>>,
    saved: HashMap<String, Saved>,
    pub dialog: Option<Dialog>,
}

pub fn frame(out: Out, write: impl FnOnce(&mut Em) -> io::Result<()>) -> io::Result<()> {
    let mut em = Emitter::new(Vec::new());
    write(&mut em)?;
    let commands = em.into_inner();
    if commands.is_empty() {
        return Ok(());
    }
    Emitter::new(out).frame(|em| em.raw(&commands))
}

pub fn get<'a>(props: &'a [Prop], name: &str) -> Option<&'a str> {
    props.iter().find_map(|p| match p {
        Prop::Value { key, value } if key == name => Some(value.as_ref()),
        _ => None,
    })
}

impl Bars {
    pub fn is_ours(kind: &str) -> bool {
        matches!(
            kind,
            "toolbar" | "toolbar-item" | "toolbar-space" | "toolbar-separator"
        )
    }

    pub fn expand(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        seq: u64,
        id: &str,
        props: HashMap<String, String>,
    ) -> io::Result<()> {
        if props.get("kind").is_some_and(|k| k == "toolbar") {
            return self.expand_bar(out, daemon, seq, id, props);
        }
        let kind = props.get("kind").cloned().unwrap_or_default();
        self.prefixes.insert(expansion_prefix(id), id.to_owned());
        let place = self.join(id, &kind, &props);
        let loose = Item {
            id: id.to_owned(),
            kind,
            props,
            width: 0.0,
            place: place.unwrap_or_default(),
        };
        frame(out, |em| {
            em.expanded_with(seq, |em| {
                em.upsert_with("view", &loose.part(), &loose.look(), |em| {
                    if loose.kind == "toolbar-item" {
                        em.slot_push("_")?;
                        em.pop()?;
                    }
                    Ok(())
                })
            })
        })?;
        self.arrange_around(out, daemon, id)
    }

    fn expand_bar(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        seq: u64,
        id: &str,
        props: HashMap<String, String>,
    ) -> io::Result<()> {
        let prefix = expansion_prefix(id);
        self.prefixes.insert(prefix.clone(), id.to_owned());
        let bar = self.bars.entry(id.to_owned()).or_insert_with(|| Bar {
            prefix,
            props: HashMap::new(),
            items: Vec::new(),
            width: 0.0,
            extras: Vec::new(),
            extra_widths: Vec::new(),
            over: HashSet::new(),
            is_open: false,
            has_more: false,
            has_menus: false,
            menu: None,
            head: Head::default(),
            has_flexible: false,
        });
        bar.props = props;
        // What isn't part of the expansion is gone.
        (bar.has_more, bar.extras) = (false, Vec::new());
        bar.head = Head::default();
        let name = bar.get("name").to_owned();
        let is_new = !name.is_empty() && !self.saved.contains_key(&name);
        if is_new {
            let setting = format!("bars_-set-{}", self.saved.len());
            let saved = Saved {
                setting: setting.clone(),
                custom: None,
            };
            self.saved.insert(name.clone(), saved);
            let props = [
                Prop::val("domain", "toolbars"),
                Prop::val("key", name),
                Prop::val("default", ""),
            ];
            frame(out, |em| em.upsert("setting", &setting, &props))?;
        }
        let bar = &self.bars[id];
        frame(out, |em| {
            em.expanded_with(seq, |em| {
                em.upsert_with("view", &bar.part("root"), &bar.root_props(), |em| {
                    em.upsert_with("view", &bar.part("row"), &bar.row_props(), |em| {
                        em.slot_push("_")?;
                        em.pop()
                    })
                })
            })
        })?;
        self.arrange(out, daemon, id)
    }

    /// Whether something is in a toolbar that is on top of a picture or so
    pub fn is_solid(&self, id: &str) -> bool {
        let bar = self.places.get(id).and_then(|bar| self.bars.get(bar));
        bar.is_some_and(Bar::is_solid)
    }

    /// Something is in a toolbar, or not any more. Returns where in it, if it is.
    pub fn join(&mut self, id: &str, kind: &str, props: &HashMap<String, String>) -> Option<Place> {
        let inside = props.get("in").filter(|i| self.bars.contains_key(*i));
        if self.places.get(id) != inside {
            self.leave(id);
        }
        let inside = inside?.clone();
        let bar = self.bars.get_mut(&inside)?;
        self.places.insert(id.to_owned(), inside);
        let at = bar.items.iter().position(|i| i.id == id);
        let item = match at {
            Some(at) => &mut bar.items[at],
            None => {
                bar.items.push(Item {
                    id: id.to_owned(),
                    kind: String::new(),
                    props: HashMap::new(),
                    width: 0.0,
                    place: Place::default(),
                });
                bar.items.last_mut()?
            }
        };
        kind.clone_into(&mut item.kind);
        item.props.clone_from(props);
        // Until it is known where it goes, it isn't seen anywhere else.
        if at.is_none() && item.is("hidden") {
            item.place.is_hidden = true;
        }
        Some(item.place)
    }

    fn leave(&mut self, id: &str) {
        if let Some(bar) = self.places.remove(id).and_then(|b| self.bars.get_mut(&b)) {
            bar.items.retain(|i| i.id != id);
        }
    }

    /// A button is in a group.
    pub fn join_group(&mut self, id: &str, group: &str) {
        let buttons = self.groups.entry(group.to_owned()).or_default();
        if !buttons.iter().any(|b| b == id) {
            buttons.push(id.to_owned());
        }
    }

    /// The buttons of a group that there are, and what each has to know. `new` is one whose props aren't known yet.
    fn spots(
        &self,
        daemon: &Daemon,
        group: &str,
        new: Option<(&str, &HashMap<String, String>)>,
    ) -> Vec<(String, Spot)> {
        let ids = self.groups.get(group).into_iter().flatten();
        let props = |id: &String| match new {
            Some((new, props)) if new == id => Some(props.clone()),
            _ => daemon.get(id).map(|state| state.props.clone()),
        };
        let all: Vec<_> = ids
            .filter_map(|id| Some((id.clone(), props(id)?)))
            .collect();
        let props: Vec<_> = all.iter().map(|(_, props)| props).collect();
        let spots = toolbar::spots(&props);
        let ids = all.into_iter().map(|(id, _)| id);
        ids.zip(spots).collect()
    }

    /// Tell a button about its spot in a group, before it is drawn.
    pub fn put_spot(
        &self,
        daemon: &Daemon,
        group: &str,
        id: &str,
        props: &mut HashMap<String, String>,
    ) {
        let spots = self.spots(daemon, group, Some((id, props)));
        if let Some((_, spot)) = spots.into_iter().find(|(button, _)| button == id) {
            toolbar::put_spot(props, spot);
        }
    }

    /// Whether all in a group go back or forward
    pub fn is_navigation(&self, daemon: &Daemon, group: &str) -> bool {
        let spots = self.spots(daemon, group, None);
        spots.first().is_some_and(|(_, spot)| spot.is_navigation)
    }

    /// Others are in a group now, so the first or last one may be another.
    pub fn settle_group(&self, out: Out, daemon: &mut Daemon, group: &str) -> io::Result<()> {
        let spots = self.spots(daemon, group, None);
        let is_navigation = spots.first().is_some_and(|(_, s)| s.is_navigation);
        let is_idle = spots.first().is_some_and(|(_, s)| s.is_idle);
        frame(out, |em| {
            if let Some(state) = daemon.get_mut(group) {
                let looks_new = toolbar::put_navigation(&mut state.props, is_navigation);
                if toolbar::put_idle(&mut state.props, is_idle) || looks_new {
                    toolbar::patch_group(em, state)?;
                }
            }
            for (id, spot) in spots {
                let Some(state) = daemon.get_mut(&id) else {
                    continue;
                };
                match toolbar::put_spot(&mut state.props, spot) {
                    (_, true) => toolbar::redraw_button(em, state)?,
                    (true, _) => toolbar::patch_button(em, state)?,
                    _ => {}
                }
            }
            Ok(())
        })
    }

    /// The buttons of something: itself, or those that are in it
    pub fn buttons_of(&self, item: &Item) -> Vec<String> {
        match item.kind.as_str() {
            "button" => vec![item.id.clone()],
            "button-group" => self.groups.get(&item.id).cloned().unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    pub fn custom(&self, name: &str) -> Option<&Custom> {
        self.saved.get(name)?.custom.as_ref()
    }

    /// Put things where they go in the toolbar that one is in.
    pub fn arrange_around(&mut self, out: Out, daemon: &mut Daemon, id: &str) -> io::Result<()> {
        match self.places.get(id).cloned() {
            Some(bar) => self.arrange(out, daemon, &bar),
            None => Ok(()),
        }
    }

    pub fn arrange(&mut self, out: Out, daemon: &mut Daemon, id: &str) -> io::Result<()> {
        let Some(bar) = self.bars.get(id) else {
            return Ok(());
        };
        let name = bar.get("name").to_owned();
        let custom = self.saved.get(&name).and_then(|s| s.custom.as_ref());
        let shown = bar.shown(custom);
        let over = bar.too_much(&shown);
        let is_custom = custom.is_some();
        let has_more = over.iter().any(|n| {
            let item = bar.item(n);
            item.is_some_and(|i| !self.buttons_of(i).is_empty())
        });
        let has_more = has_more || bar.has_menus;
        let dialog = self.dialog.as_ref().filter(|d| d.bar == id);
        let is_open = dialog.is_some();
        let held = dialog.and_then(Dialog::held_at);
        let held_name = held.and_then(|h| shown.get(h)).cloned();
        let bar = self.bars.get_mut(id).expect("it was there");
        let is_flexible = |name: &&String| {
            let item = bar.item(name);
            *name == "flexible-space" || item.is_some_and(|i| i.is("flexible"))
        };
        // On a phone, all buttons are after the title, also those before a flexible space.
        let has_title = phone::is_on() && !is_open && !bar.head.title.is_empty();
        let is_left_out = |item: &Item| has_title && item.name() == "flexible-space";
        let has_flexible = shown
            .iter()
            .filter(|n| !over.contains(*n))
            .filter(|n| !bar.item(n).is_some_and(is_left_out))
            .any(|n| is_flexible(&n));
        frame(out, |em| {
            if (bar.is_open, bar.has_flexible) != (is_open, has_flexible) {
                bar.has_flexible = has_flexible;
                bar.is_open = is_open;
                bar.draw_head(em, &bar.head)?;
                em.patch("view", &bar.part("root"), &bar.root_props())?;
                em.patch("view", &bar.part("row"), &bar.row_props())?;
            }
            for item in &mut bar.items {
                let name = item.name().to_owned();
                let is_left_out = is_left_out(item);
                let at = shown.iter().position(|n| *n == name);
                let place = match is_custom {
                    // The common ones are ours then.
                    true if item.is_common() => Place {
                        order: None,
                        is_hidden: true,
                        is_held: false,
                        is_open,
                    },
                    true => Place {
                        order: at.map(|a| a + 1),
                        is_hidden: at.is_none() || over.contains(&name),
                        is_held: held_name.as_ref() == Some(&name),
                        is_open,
                    },
                    false => Place {
                        order: None,
                        is_hidden: item.is("hidden") || is_left_out || over.contains(&name),
                        is_held: !item.is_common() && held_name.as_ref() == Some(&name),
                        is_open,
                    },
                };
                if item.place == place {
                    continue;
                }
                item.place = place;
                match item.kind.as_str() {
                    "button" | "button-group" => {
                        if let Some(state) = daemon.get_mut(&item.id) {
                            toolbar::put_at(&mut state.props, place);
                            toolbar::patch_place(em, state, place)?;
                        }
                    }
                    _ => em.patch("view", &item.part(), &item.look())?,
                }
            }
            let extras = shown.iter().enumerate();
            let extras = extras.filter(|(_, n)| is_custom && is_common(n));
            let extras: Vec<_> = extras.map(|(at, n)| (at + 1, n.as_str())).collect();
            let names = extras.iter().map(|(at, n)| {
                let is_held = held.is_some_and(|h| h + 1 == *at);
                format!("{at} {n} {is_open} {is_held}")
            });
            let names: Vec<String> = names.collect();
            if names != bar.extras {
                for n in extras.len()..bar.extras.len() {
                    em.destroy("view", &bar.part(&format!("ex{n}")))?;
                }
                em.patch_with("view", &bar.part("row"), &[], |em| {
                    bar.draw_extras(em, &extras, held.map(|h| h + 1))
                })?;
                bar.extra_widths.resize(extras.len(), 0.0);
                bar.extras = names;
            }
            if has_more != bar.has_more {
                bar.has_more = has_more;
                match has_more {
                    true => {
                        em.patch_with("view", &bar.part("root"), &[], |em| bar.draw_more(em))?
                    }
                    false => em.destroy("view", &bar.part("end"))?,
                }
            }
            bar.over = over;
            Ok(())
        })?;
        match is_open {
            true => self.draw_covers(out),
            false => Ok(()),
        }
    }

    /// Give the pages of `navigation-view`s to the toolbars that they name, and take them from others.
    pub fn set_heads(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        mut heads: HashMap<String, Head>,
    ) -> io::Result<()> {
        let mut changed = Vec::new();
        for (id, bar) in &mut self.bars {
            let head = heads.remove(id).unwrap_or_default();
            if bar.head != head {
                let old = std::mem::replace(&mut bar.head, head);
                frame(&mut *out, |em| bar.draw_head(em, &old))?;
                changed.push(id.clone());
            }
        }
        changed
            .iter()
            .try_for_each(|id| self.arrange(&mut *out, daemon, id))
    }

    /// The `navigation-view` that a button goes back in, if it is one of those in toolbars
    pub fn page_behind(&self, button: &str) -> Option<String> {
        let (id, part) = self.owner_of(button)?;
        let bar = self.bars.get(&id).filter(|_| part == "goback")?;
        bar.head.back.clone()
    }

    /// The menus of apps may be others now, or this is on a phone, or not any more. Say with `is_other` that
    /// it is the latter, as toolbars look different then.
    pub fn update_menus(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        menus: &menus::Menus,
        is_other: bool,
    ) -> io::Result<()> {
        let ids: Vec<String> = self.bars.keys().cloned().collect();
        for id in ids {
            let Some(bar) = self.bars.get_mut(&id) else {
                continue;
            };
            // An app can have others, such as one for the style of a text.
            let is_at_top = bar.get("class").contains("safe-top") && !bar.is_at_bottom();
            let can = phone::is_on() && is_at_top && bar.get("menus") != "false";
            let has_menus = can && !menus.of(&id, bar.get("window")).is_empty();
            if is_other {
                let mut props = bar.root_props();
                if !bar.is_at_bottom() {
                    props.push(Prop::remove("order"));
                }
                // The button has another icon there.
                let had_more = std::mem::take(&mut bar.has_more);
                frame(&mut *out, |em| {
                    em.patch("view", &bar.part("root"), &props)?;
                    match had_more {
                        true => em.destroy("view", &bar.part("end")),
                        false => Ok(()),
                    }
                })?;
            }
            if bar.has_menus != has_menus || is_other {
                bar.has_menus = has_menus;
                self.arrange(&mut *out, daemon, &id)?;
            }
        }
        Ok(())
    }

    /// The menus that the button with more has to show, for a toolbar
    fn has_menus(&self, id: &str) -> bool {
        self.bars.get(id).is_some_and(|b| b.has_menus)
    }

    fn arrange_all(&mut self, out: Out, daemon: &mut Daemon, name: &str) -> io::Result<()> {
        let bars = self.bars.iter().filter(|(_, b)| b.get("name") == name);
        let bars: Vec<String> = bars.map(|(id, _)| id.clone()).collect();
        bars.iter().try_for_each(|b| self.arrange(out, daemon, b))
    }

    /// Something of a toolbar has another size.
    pub fn measure(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        id: &str,
        props: &[Prop],
    ) -> io::Result<()> {
        let width = get(props, "width").and_then(number).unwrap_or(0.0);
        let Some(bar) = self.places.get(id).and_then(|b| self.bars.get_mut(b)) else {
            return Ok(());
        };
        let item = bar.items.iter_mut().find(|i| i.id == id);
        // What is hidden has none, but needs as much as before to be there again.
        match item.filter(|i| width > 0.0 && i.width != width) {
            Some(item) => item.width = width,
            None => return Ok(()),
        }
        self.arrange_around(out, daemon, id)
    }

    /// Something else than before is to be in the toolbars with a name. Without `is_saved`, it is only for
    /// as long as someone moves something.
    pub fn change(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        name: &str,
        shown: Option<Vec<String>>,
        is_saved: bool,
    ) -> io::Result<()> {
        let mut bars = self.bars.values().filter(|b| b.get("name") == name);
        let Some(bar) = bars.next() else {
            return Ok(());
        };
        let shown = shown.filter(|s| !is_saved || *s != bar.usual());
        let custom = shown.map(|shown| {
            let items = bar.items.iter().filter(|i| !i.is_common());
            let out = items.map(|i| i.name().to_owned());
            let out = out.filter(|n| !shown.contains(n)).collect();
            Custom { shown, out }
        });
        let Some(saved) = self.saved.get_mut(name) else {
            return Ok(());
        };
        if is_saved {
            frame(out, |em| match &custom {
                Some(custom) => {
                    let value = Prop::val("value", custom.write());
                    em.message("set", &saved.setting, &[value, Prop::val("type", "list")])
                }
                None => em.message("unset", &saved.setting, &[]),
            })?;
        }
        saved.custom = custom;
        self.arrange_all(out, daemon, name)
    }

    /// The toolbar or the part of one that an object belongs to, and which part of it that is
    pub fn owner_of(&self, part: &str) -> Option<(String, String)> {
        let part = part.rsplit(':').next().unwrap_or(part);
        if let Some(part) = part.strip_prefix("bars_-") {
            return Some((String::new(), part.to_owned()));
        }
        let mut dashes = part.match_indices('-').rev();
        dashes.find_map(|(at, _)| {
            let owner = self.prefixes.get(&part[..at])?;
            Some((owner.clone(), part[at + 1..].to_owned()))
        })
    }

    pub fn on_event(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        kind: &str,
        (id, part): &(String, String),
        props: &[Prop],
        menus: &menus::Menus,
    ) -> io::Result<Answer> {
        if id.is_empty() {
            if let Some(setting) = part.strip_prefix("set-").filter(|_| kind == "change") {
                return self.on_setting(out, daemon, setting, props);
            }
            return self.on_dialog(out, daemon, kind, part, props);
        }
        let Some(bar) = self.bars.get_mut(id) else {
            if kind == "resize" {
                self.measure(out, daemon, id, props)?;
            }
            return Ok((kind == "resize").into());
        };
        let seat = get(props, "seat").map(|s| Prop::val("seat", s.to_owned()));
        match (kind, part.as_str()) {
            ("resize", "row") => {
                let width = get(props, "width").and_then(number).unwrap_or(0.0);
                bar.width = width + if bar.has_more { more() } else { 0.0 };
                self.arrange(out, daemon, id)?;
            }
            ("resize", part) => {
                let extra = part
                    .strip_prefix("ex")
                    .and_then(|n| n.parse::<usize>().ok());
                let width = get(props, "width").and_then(number).unwrap_or(0.0);
                if let Some(extra) = extra.and_then(|n| bar.extra_widths.get_mut(n)) {
                    *extra = width;
                }
            }
            ("dragover" | "dragleave" | "drop", _) => {
                return self.on_bar(out, daemon, kind, id, part, props);
            }
            // What isn't about the toolbar is for the window, which can be moved with it.
            ("pointerdown", "root") => {
                if get(props, "button") != Some("2") || bar.get("name").is_empty() {
                    return Ok(false.into());
                }
                let mut popup: Vec<Prop> = [("client-x", "x"), ("client-y", "y")]
                    .iter()
                    .filter_map(|(from, to)| Some(Prop::val(*to, get(props, from)?.to_owned())))
                    .collect();
                popup.extend(seat);
                bar.menu = Some("menu");
                frame(out, |em| {
                    em.upsert_with("popup", &bar.part("menu"), &popup, |em| {
                        let label = [Prop::val("label", "Customize Toolbar…")];
                        em.upsert("menu-item", &bar.part("customize"), &label)
                    })
                })?;
            }
            ("press", "more") => {
                let mut popup = vec![Prop::val("at", bar.part("end"))];
                popup.extend(seat);
                bar.menu = Some("over");
                let bar = &self.bars[id];
                let shown = bar.shown(self.custom(bar.get("name")));
                let over = shown.iter().filter(|n| bar.over.contains(*n));
                let groups: Vec<_> = over
                    .filter_map(|n| bar.item(n))
                    .map(|i| self.buttons_of(i))
                    .filter(|b| !b.is_empty())
                    .collect();
                let titles: Vec<Title> = match self.has_menus(id) {
                    true => menus.of(id, bar.get("window")),
                    false => Vec::new(),
                };
                frame(out, |em| {
                    em.upsert_with("popup", &bar.part("over"), &popup, |em| {
                        for (n, group) in groups.iter().enumerate() {
                            if n > 0 {
                                let line = [Prop::val("type", "separator")];
                                em.upsert("menu-item", &bar.part(&format!("line{n}")), &line)?;
                            }
                            for button in group {
                                draw_entry(em, daemon, bar, button)?;
                            }
                        }
                        if !groups.is_empty() && !titles.is_empty() {
                            let line = [Prop::val("type", "separator")];
                            em.upsert("menu-item", &bar.part("lineapp"), &line)?;
                        }
                        menus::draw(em, &titles, |name| bar.part(name))
                    })
                })?;
            }
            ("activate", "customize") => self.customize(out, daemon, id, props)?,
            ("activate", part) => {
                if let Some(button) = part.strip_prefix("do-") {
                    // It is in the same client as the toolbar.
                    let button = match id.split_once(':') {
                        Some((client, _)) => format!("{client}:{button}"),
                        None => button.to_owned(),
                    };
                    let seq = daemon.next_seq("press");
                    frame(out, |em| em.event("press", seq, &button, seat.as_slice()))?;
                }
            }
            ("close", _) => {
                if let Some(menu) = bar.menu.take() {
                    frame(out, |em| em.destroy("popup", &bar.part(menu)))?;
                }
            }
            _ => return Ok(false.into()),
        }
        Ok(true.into())
    }

    /// Something was chosen, here or by another program.
    fn on_setting(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        setting: &str,
        props: &[Prop],
    ) -> io::Result<Answer> {
        let setting = format!("bars_-set-{setting}");
        let mut all = self.saved.iter_mut();
        if let Some((name, saved)) = all.find(|(_, s)| s.setting == setting) {
            let name = name.clone();
            saved.custom = Custom::parse(get(props, "value").unwrap_or_default());
            self.arrange_all(out, daemon, &name)?;
            self.draw_dialog(out, daemon)?;
        }
        Ok(true.into())
    }

    /// `id` can be anything with a name of ours. Returns whether it is only about us.
    pub fn destroy(&mut self, out: Out, daemon: &mut Daemon, id: &str) -> io::Result<bool> {
        self.groups.remove(id);
        let has = |(group, buttons): (&String, &Vec<String>)| {
            buttons.iter().any(|b| b == id).then(|| group.clone())
        };
        if let Some(group) = self.groups.iter().find_map(has) {
            if let Some(buttons) = self.groups.get_mut(&group) {
                buttons.retain(|b| b != id);
            }
            self.settle_group(out, daemon, &group)?;
        }
        let place = self.places.get(id).cloned();
        self.leave(id);
        if let Some(place) = place {
            self.arrange(out, daemon, &place)?;
        }
        if let Some(bar) = self.bars.remove(id) {
            if let Some(menu) = bar.menu {
                frame(out, |em| em.destroy("popup", &bar.part(menu)))?;
            }
            self.places.retain(|_, b| b != id);
            if self.dialog.as_ref().is_some_and(|d| d.bar == id) {
                self.close_dialog(out, daemon)?;
            }
        }
        let prefix = expansion_prefix(id);
        Ok(self.prefixes.remove(&prefix).is_some())
    }
}

/// A button that there is no space for, as an item of a menu
fn draw_entry(em: &mut Em, daemon: &Daemon, bar: &Bar, id: &str) -> io::Result<()> {
    let Some(button) = daemon.get(id) else {
        return Ok(());
    };
    let label = button.props.get("label").cloned().unwrap_or_default();
    let mut props = vec![Prop::val("label", label)];
    if button.disabled {
        props.push(Prop::flag("disabled"));
    }
    if button.props.get("selected").is_some_and(|v| v != "false") {
        props.extend([Prop::val("type", "radio"), Prop::flag("checked")]);
    }
    let local = id.rsplit(':').next().unwrap_or(id);
    em.upsert("menu-item", &bar.part(&format!("do-{local}")), &props)
}

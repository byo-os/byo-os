//! Toolbars: what is in one, what someone has made of it, and where there is space for it. See
//! `TOOLBARS.md`. The window to change one is in `customize.rs`.
//!
//! The things in a toolbar are ordinary children of it, made by the app. This only gives each an
//! `order`, or hides it, so they can be in another order than the app has them in.

use std::collections::{HashMap, HashSet};
use std::io::{self, Write};

use byo::emitter::Emitter;
use byo::protocol::Prop;
use byo_kit::mirror;
use byo_kit::native::Native;
use byo_kit::{tr, trc_later};

use crate::customize::Dialog;
use crate::native_bars;
use crate::phone;
use crate::state::{Daemon, expansion_prefix, number};
use crate::toolbar::{self, AT_END, GroupSpot, OPENS_MENU, SOLID, UNFOLDS};

pub type Out<'a> = &'a mut dyn Write;
pub type Em = Emitter<Vec<u8>>;

/// Those that there can be any number of, and what they are called
pub const COMMON: [(&str, &str); 3] = [
    ("space", trc_later!("toolbar", "Space")),
    ("flexible-space", trc_later!("toolbar", "Flexible Space")),
    ("separator", trc_later!("toolbar", "Separator")),
];

/// Between two things, as in the classes of the row
const GAP: f64 = 8.0;

/// What the button for all that has no space needs. On a phone, it is larger, as all are.
fn more(is_phone: bool) -> f64 {
    GAP + if is_phone { 38.0 } else { 32.0 }
}

/// The button that a field is folded into
const UNFOLD: &str = "unfold";

/// The one at the start that goes back to the page before
const GO_BACK: &str = "goback";

/// For things without a `min-width` that get smaller by themselves. On a phone, others go sooner, so that one
/// can still read a title.
fn least(is_phone: bool) -> f64 {
    if is_phone { 120.0 } else { 48.0 }
}

/// The title has `-1`.
const BEFORE_HEAD: i32 = -2;

/// One thing in a toolbar
#[derive(Debug)]
pub struct Item {
    pub id: String,
    pub kind: String,
    pub props: HashMap<String, String>,
    width: f64,
    /// Where it is, as it was sent: its order, and whether it is hidden
    place: Place,
    /// Its name is below it.
    has_caption: bool,
    /// The button that it is folded into is there.
    has_button: bool,
    /// Its toolbar is on top of a picture or so.
    is_solid: bool,
}

/// Whether there is only a button for a field to search in, as a phone has no space for it next to the title
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Fold {
    /// It is as the app has it.
    #[default]
    Never,
    Folded,
    /// Someone has pressed that button, so the field has all of the toolbar.
    Unfolded,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Place {
    pub order: Option<i32>,
    pub is_hidden: bool,
    /// Someone drags it, so there is only the space for it.
    pub is_held: bool,
    /// Its toolbar is being changed.
    pub is_open: bool,
    pub is_on_phone: bool,
    pub fold: Fold,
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

    /// What it is called below it, if toolbars have that. What takes all the space, such as a title, has no name there.
    fn caption(&self) -> Option<&str> {
        let label = self.get("label");
        (self.kind == "toolbar-item" && !self.is("flexible") && !label.is_empty()).then_some(label)
    }

    /// Whether it is a field that there can be a button for. One that is flexible gets smaller by itself.
    fn can_fold(&self) -> bool {
        self.is("field") && self.caption().is_some()
    }

    fn fold(&self) -> Fold {
        match self.can_fold() {
            true => self.place.fold,
            false => Fold::Never,
        }
    }

    /// The button for a field that is folded
    fn draw_button(&self, em: &mut Em) -> io::Result<()> {
        let mut props = vec![
            Prop::val("icon", "sf:magnifyingglass fd:system-search"),
            Prop::val("label", self.get("label").to_owned()),
            Prop::val("variant", "bubble"),
            Prop::flag(UNFOLDS),
            Prop::val(SOLID, self.is_solid.to_string()),
        ];
        // Something is in the field, as only the app can know.
        props.extend(self.is("selected").then(|| Prop::flag("selected")));
        em.upsert("button", &self.button_part(), &props)
    }

    fn button_part(&self) -> String {
        format!("{}-{UNFOLD}", expansion_prefix(&self.id))
    }

    /// Of the view that is around what such an item has in it
    fn inner(&self) -> [Prop; 1] {
        let own = self.get("class");
        match self.fold() {
            Fold::Never => {}
            Fold::Folded => return [Prop::val("class", "hidden")],
            Fold::Unfolded => {
                let class = format!("flex-row items-center w-full {own}");
                return [Prop::val("class", class)];
            }
        }
        let height = match toolbar::shows_captions(self.place.is_on_phone) {
            true => format!("h-[{}px]", toolbar::row_height()),
            false => String::new(),
        };
        [Prop::val(
            "class",
            format!("flex-row items-center shrink-0 {own} {height}"),
        )]
    }

    fn patch_caption(&self, em: &mut Em) -> io::Result<()> {
        let shown = toolbar::shows_captions(self.place.is_on_phone);
        let id = format!("{}-caption", expansion_prefix(&self.id));
        toolbar::patch_caption(em, &id, self.caption().filter(|_| shown), false)
    }

    /// Its place or the look of all toolbars has changed.
    fn patch(&mut self, em: &mut Em, daemon: &mut Daemon) -> io::Result<()> {
        let shown = toolbar::shows_captions(self.place.is_on_phone);
        let was_shown = std::mem::replace(&mut self.has_caption, shown);
        let is_about_caption = shown || was_shown;
        if matches!(self.kind.as_str(), "button" | "button-group") {
            let Some(state) = daemon.get_mut(&self.id) else {
                return Ok(());
            };
            toolbar::put_at(&mut state.props, self.place);
            return toolbar::patch_place(em, state, self.place, is_about_caption);
        }
        if self.caption().is_none() {
            return em.patch("view", &self.part(), &self.look());
        }
        em.patch("view", &self.inner_part(), &self.inner())?;
        em.patch("view", &self.part(), &self.look())?;
        let is_folded = self.fold() == Fold::Folded;
        let was_folded = std::mem::replace(&mut self.has_button, is_folded);
        match (was_folded, is_folded) {
            (false, true) => {
                em.patch_with("view", &self.part(), &[], |em| self.draw_button(em))?;
            }
            (true, false) => em.destroy("button", &self.button_part())?,
            _ => {}
        }
        match is_about_caption {
            true => em.patch_with("view", &self.part(), &[], |em| self.patch_caption(em)),
            false => Ok(()),
        }
    }

    fn inner_part(&self) -> String {
        format!("{}-look", expansion_prefix(&self.id))
    }

    /// The view of a kind that is only for toolbars
    fn look(&self) -> Vec<Prop> {
        let own = self.get("class");
        let class = match self.name() {
            _ if self.fold() == Fold::Unfolded => "flex-col flex-1 min-w-0".to_owned(),
            _ if self.caption().is_some() => toolbar::place_class(""),
            name if is_common(name) => common_class(name, self.place.is_open).to_owned(),
            _ if self.is("flexible") => format!("flex-row items-center flex-1 min-w-0 {own}"),
            _ => format!("flex-row items-center shrink-0 {own}"),
        };
        let class = match self.place.is_hidden {
            true => "hidden".to_owned(),
            false if self.place.is_held => format!("{class} opacity-0"),
            false => class,
        };
        // An app can give the focus to its field while that is folded.
        let events = match self.fold() {
            Fold::Never => "resize",
            _ => "resize,focus capture,blur capture",
        };
        let mut props = vec![Prop::val("class", class), Prop::val("events", events)];
        props.extend(self.place.props());
        props
    }

    /// How much space it needs, if that is known
    fn needs(&self, is_phone: bool) -> f64 {
        match self.name() {
            "flexible-space" => 0.0,
            "space" => 16.0,
            "separator" => 1.0,
            _ if self.is("flexible") => {
                number(self.get("min-width")).unwrap_or_else(|| least(is_phone))
            }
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
    fn needs(&self, is_phone: bool) -> f64 {
        match self.title.chars().count() {
            0 => 0.0,
            count => (count as f64 * 9.0 + 8.0).min(if is_phone { 120.0 } else { 100.0 }),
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
    /// How wide that is, if it has been there, as a platform can have its own
    more_width: Option<f64>,
    /// How much of `width` is not in the row, but next to it for that button
    beside: f64,
    menu: Option<&'static str>,
    head: Head,
    /// What of that is drawn
    drawn: Head,
    /// The field that has all of it now
    unfolded: Option<String>,
    /// That has the focus, or is about to get it.
    is_typing: bool,
    /// Something else in it takes the space that is left, so the title doesn't.
    has_flexible: bool,
    drawn_by: DrawnBy,
}

/// Who draws what is behind the things in a toolbar
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum DrawnBy {
    #[default]
    Us,
    Platform,
    /// The title and the button to go back are also its own.
    PlatformWithTitle,
}

impl DrawnBy {
    fn new(native: &Native) -> Self {
        match (native.has("toolbar"), native.has("toolbar-title")) {
            (false, _) => Self::Us,
            (true, false) => Self::Platform,
            (true, true) => Self::PlatformWithTitle,
        }
    }
}

/// The setting for the look of all toolbars
const LOOK: &str = "bars_-look";
const LOOK_PART: &str = "look";

impl Bar {
    pub fn get(&self, name: &str) -> &str {
        self.props.get(name).map_or("", String::as_str)
    }

    pub fn part(&self, name: &str) -> String {
        format!("{}-{name}", self.prefix)
    }

    fn is_on_phone(&self) -> bool {
        phone::is_on(&self.props)
    }

    /// What kind of object all of it is in
    fn root_kind(&self) -> &'static str {
        match self.drawn_by {
            DrawnBy::Us => "view",
            _ => "native",
        }
    }

    /// Change the view around it, and put something into that.
    fn patch_root(
        &self,
        em: &mut Em,
        props: &[Prop],
        put: impl FnOnce(&mut Em) -> io::Result<()>,
    ) -> io::Result<()> {
        em.patch_with(self.root_kind(), &self.part("root"), props, put)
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

    /// Whether fields are folded: on a phone, where a title needs the space. While things are moved, all are there.
    fn folds(&self, is_open: bool) -> bool {
        self.is_on_phone() && !is_open && !self.head.title.is_empty()
    }

    /// What is at the start now. A field that is unfolded has the place of the title, and there is always a way back.
    fn head_now(&self) -> Head {
        match self.unfolded {
            Some(_) => Head {
                back: Some(self.head.back.clone().unwrap_or_default()),
                title: String::new(),
            },
            None => self.head.clone(),
        }
    }

    /// What the button for more takes, with the space before it
    fn more(&self) -> f64 {
        self.more_width
            .map_or_else(|| more(self.is_on_phone()), |width| GAP + width)
    }

    /// Those that have to go for the rest to fit, the least important first, and of those the last.
    /// With `folds`, only the button of a field counts, which always stays, as there is no other way to get to the field.
    /// It is as wide as the one for more, whatever was measured before.
    fn too_much(&self, shown: &[String], folds: bool) -> HashSet<String> {
        let mut over = HashSet::new();
        if self.width <= 0.0 {
            return over;
        }
        let is_phone = self.is_on_phone();
        let needs = |name: &String| match self.item(name) {
            Some(item) if folds && item.can_fold() => self.more() - GAP,
            Some(item) => item.needs(is_phone),
            None if name == "space" => 16.0,
            None => 1.0,
        };
        // Without that of a platform, which isn't in the row.
        let has_title = self.drawn_by != DrawnBy::PlatformWithTitle;
        let title = Some(self.head.needs(is_phone)).filter(|t| has_title && *t > 0.0);
        let sum = |over: &HashSet<String>| {
            let left = shown.iter().filter(|n| !over.contains(*n));
            let left: Vec<f64> = title.into_iter().chain(left.map(needs)).collect();
            left.iter().sum::<f64>() + GAP * left.len().saturating_sub(1) as f64
        };
        if sum(&over) <= self.width + 0.5 {
            return over;
        }
        let items = shown.iter().filter_map(|n| self.item(n)).enumerate();
        let mut items: Vec<_> = items
            .filter(|(_, i)| !i.is("always") && !i.is_common() && !(folds && i.can_fold()))
            .map(|(at, i)| (number(i.get("priority")).unwrap_or(0.0), at, i.name()))
            .collect();
        items.sort_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
        for (.., name) in items {
            if sum(&over) <= self.width - self.more() + 0.5 {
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
        // Without our own title, nothing else would move them to the end.
        let is_after_title = self.drawn_by == DrawnBy::PlatformWithTitle
            && !(self.is_open || self.has_flexible || self.drawn.title.is_empty());
        let end = if is_after_title { "justify-end" } else { "" };
        let class = format!("flex-row flex-1 min-w-0 items-center gap-tool {class} {end}");
        [Prop::val("class", class), Prop::val("events", events)]
    }

    /// Whether it is below everything else now
    fn is_at_bottom(&self) -> bool {
        self.is_on_phone() && self.get("place") == "bottom"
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
        let class = "min-h-tool shrink-0 flex-row items-center gap-tool";
        let class = match self.drawn_by {
            DrawnBy::Us => format!("{class} skin-toolbar {}", self.own_class()),
            _ => format!("{class} {}", native_bars::frame(&self.own_class())),
        };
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
        // Fields for searching hang down from it, over what is below.
        props.extend(mirror::is_vertical().then(|| Prop::val("z", "1")));
        // It is the last one of a column then.
        let order = self.is_at_bottom().then(|| Prop::val("order", "1000000"));
        props.extend(order);
        if self.drawn_by != DrawnBy::Us {
            props.push(Prop::val("widget", "toolbar"));
            props.extend(self.is_solid().then(|| Prop::flag(SOLID)));
        }
        props
    }

    /// The title and the button to go back, for a platform that has places of its own for them
    fn platform_head(&self) -> [Prop; 2] {
        // While things are moved, only they are there.
        let title = Some(&self.drawn.title).filter(|t| !t.is_empty() && !self.is_open);
        [
            title.map_or(Prop::remove("title"), |t| Prop::val("title", t.clone())),
            match self.drawn.back {
                Some(_) => Prop::val("back", tr!("Back")),
                None => Prop::remove("back"),
            },
        ]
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

    /// Have the button to go back and the title at the start, or don't.
    fn draw_head(&mut self, em: &mut Em) -> io::Result<()> {
        let now = self.head_now();
        let old = std::mem::replace(&mut self.drawn, now);
        if self.drawn_by == DrawnBy::PlatformWithTitle {
            self.patch_root(em, &self.platform_head(), |_| Ok(()))?;
            return em.patch("view", &self.part("row"), &self.row_props());
        }
        // It is before everything else, whatever order that has.
        let first = || Prop::val("order", "-1");
        match (&self.drawn.back, &old.back) {
            (Some(_), None) => self.patch_root(em, &[], |em| {
                let place = [Prop::val("class", "shrink-0"), first()];
                em.upsert_with("view", &self.part("start"), &place, |em| {
                    let props = [
                        Prop::val("icon", "sf:chevron.left fd:go-previous"),
                        Prop::val("label", tr!("Back")),
                        Prop::val("variant", "bubble"),
                        Prop::flag(toolbar::GOES_BACK),
                        Prop::val(SOLID, self.is_solid().to_string()),
                    ];
                    em.upsert("button", &self.part(GO_BACK), &props)
                })
            })?,
            (None, Some(_)) => em.destroy("view", &self.part("start"))?,
            _ => {}
        }
        if self.drawn.title.is_empty() {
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
            Prop::val("content", self.drawn.title.clone()),
            Prop::val("class", look),
            first(),
        ];
        em.patch_with("view", &self.part("row"), &[], |em| {
            em.upsert("text", &self.part("heading"), &props)
        })
    }

    fn draw_more(&self, em: &mut Em) -> io::Result<()> {
        let is_native = self.drawn_by != DrawnBy::Us;
        let props = [
            Prop::val(
                "icon",
                match self.is_on_phone() || is_native {
                    true => "sf:ellipsis fd:view-more-symbolic fd:open-menu",
                    false => "sf:chevron.right.2 fd:pan-end sf:ellipsis",
                },
            ),
            Prop::val("label", tr!("More")),
            Prop::val("variant", "bubble"),
            Prop::val(SOLID, self.is_solid().to_string()),
            Prop::flag(OPENS_MENU),
            Prop::flag(AT_END),
        ];
        // Menus open next to views.
        let place = [
            Prop::val("class", "shrink-0"),
            Prop::val("order", "1000000"),
            Prop::val("events", "resize"),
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
    drawn_by: DrawnBy,
    /// The `navigation-view`s that there is only space for one page of
    paged: HashSet<String>,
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
        let is_solid = self.is_solid(id);
        let loose = Item {
            id: id.to_owned(),
            kind,
            props,
            width: 0.0,
            place: place.unwrap_or_default(),
            has_caption: false,
            has_button: false,
            is_solid,
        };
        frame(out, |em| {
            em.expanded_with(seq, |em| {
                em.upsert_with("view", &loose.part(), &loose.look(), |em| {
                    if loose.caption().is_some() {
                        em.upsert_with("view", &loose.inner_part(), &loose.inner(), |em| {
                            em.slot_push("_")?;
                            em.pop()
                        })?;
                        if toolbar::shows_captions(loose.place.is_on_phone) {
                            loose.patch_caption(em)?;
                        }
                        if loose.fold() == Fold::Folded {
                            loose.draw_button(em)?;
                        }
                    } else if loose.kind == "toolbar-item" {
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
            more_width: None,
            beside: 0.0,
            menu: None,
            head: Head::default(),
            drawn: Head::default(),
            unfolded: None,
            is_typing: false,
            has_flexible: false,
            drawn_by: DrawnBy::Us,
        });
        bar.props = props;
        bar.drawn_by = self.drawn_by;
        // What isn't part of the expansion is gone.
        (bar.has_more, bar.extras) = (false, Vec::new());
        bar.drawn = Head::default();
        // On a phone, someone may just be typing into a field.
        if !bar.is_on_phone() {
            (bar.head, bar.unfolded) = (Head::default(), None);
        }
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
                em.upsert_with(
                    bar.root_kind(),
                    &bar.part("root"),
                    &bar.root_props(),
                    |em| {
                        em.upsert_with("view", &bar.part("row"), &bar.row_props(), |em| {
                            em.slot_push("_")?;
                            em.pop()
                        })
                    },
                )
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
        let (is_on_phone, is_solid) = (bar.is_on_phone(), bar.is_solid());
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
                    has_caption: false,
                    has_button: false,
                    is_solid,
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
        item.place.is_on_phone = is_on_phone;
        item.has_caption = toolbar::shows_captions(is_on_phone);
        item.has_button = item.fold() == Fold::Folded;
        Some(item.place)
    }

    pub fn is_empty(&self) -> bool {
        self.bars.is_empty() && self.groups.is_empty()
    }

    /// Others may draw toolbars from now on.
    pub fn set_native(&mut self, native: &Native) {
        self.drawn_by = DrawnBy::new(native);
    }

    /// The interface goes in another direction.
    pub fn turned(&mut self, out: Out) -> io::Result<()> {
        let z = match mirror::is_vertical() {
            true => Prop::val("z", "1"),
            false => Prop::remove("z"),
        };
        frame(out, |em| {
            let mut bars = self.bars.values();
            bars.try_for_each(|b| b.patch_root(em, std::slice::from_ref(&z), |_| Ok(())))
        })
    }

    /// Everything in toolbars looks different now.
    pub fn restyle(&mut self, out: Out, daemon: &mut Daemon) -> io::Result<()> {
        let mut items = self.bars.values_mut().flat_map(|b| &mut b.items);
        frame(out, |em| items.try_for_each(|item| item.patch(em, daemon)))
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
    ) -> Vec<(String, GroupSpot)> {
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
        let mut shown = bar.shown(custom);
        let is_open = self.dialog.as_ref().is_some_and(|d| d.bar == id);
        // The sidebar is a page of its own then, and one gets there by going back.
        let app = id.split_once(':').map_or("", |(app, _)| app);
        let is_idle = |item: &Item| {
            let side = item.props.get("toggles").filter(|_| !is_open);
            side.is_some_and(|side| self.paged.contains(&format!("{app}:{side}")))
        };
        let idle: HashSet<String> = (bar.items.iter().filter(|i| is_idle(i)))
            .map(|i| i.name().to_owned())
            .collect();
        shown.retain(|name| !idle.contains(name));
        let folds = bar.folds(is_open);
        let unfolded = bar.unfolded.clone().filter(|id| {
            let mut items = shown.iter().filter_map(|n| bar.item(n));
            folds && items.any(|i| i.id == *id && i.can_fold())
        });
        let over = match &unfolded {
            // Nothing else is there then.
            Some(field) => {
                shown.retain(|n| bar.item(n).is_some_and(|i| i.id == *field));
                HashSet::new()
            }
            None => bar.too_much(&shown, folds),
        };
        let is_custom = custom.is_some();
        let has_more = over.iter().any(|n| {
            let item = bar.item(n);
            item.is_some_and(|i| !self.buttons_of(i).is_empty())
        });
        let dialog = self.dialog.as_ref().filter(|d| d.bar == id);
        let held = dialog.and_then(Dialog::held_at);
        let held_name = held.and_then(|h| shown.get(h)).cloned();
        let bar = self.bars.get_mut(id).expect("it was there");
        let is_flexible = |name: &&String| {
            let item = bar.item(name);
            *name == "flexible-space" || item.is_some_and(|i| i.is("flexible"))
        };
        // On a phone, all buttons are after the title, also those before a flexible space.
        let is_on_phone = bar.is_on_phone();
        let is_left_out = |item: &Item| match &unfolded {
            Some(field) => item.id != *field,
            None => folds && item.name() == "flexible-space",
        };
        let has_flexible = shown
            .iter()
            .filter(|n| !over.contains(*n))
            .filter(|n| !bar.item(n).is_some_and(is_left_out))
            .any(|n| is_flexible(&n));
        let has_flexible = has_flexible || unfolded.is_some();
        frame(out, |em| {
            bar.unfolded.clone_from(&unfolded);
            let is_new = (bar.is_open, bar.has_flexible) != (is_open, has_flexible);
            (bar.is_open, bar.has_flexible) = (is_open, has_flexible);
            if is_new || bar.drawn != bar.head_now() {
                bar.draw_head(em)?;
            }
            if is_new {
                bar.patch_root(em, &bar.root_props(), |_| Ok(()))?;
                em.patch("view", &bar.part("row"), &bar.row_props())?;
            }
            for item in &mut bar.items {
                let name = item.name().to_owned();
                let is_left_out = is_left_out(item);
                let at = shown.iter().position(|n| *n == name);
                // What opens the sidebar is next to it, before the title.
                let is_first = at == Some(0) && item.props.contains_key("toggles");
                let before = is_first.then_some(BEFORE_HEAD);
                let fold = match &unfolded {
                    _ if !folds || !item.can_fold() => Fold::Never,
                    Some(field) if item.id == *field => Fold::Unfolded,
                    _ => Fold::Folded,
                };
                let place = match is_custom {
                    // The common ones are ours then.
                    true if item.is_common() => Place {
                        order: None,
                        is_hidden: true,
                        is_held: false,
                        is_open,
                        is_on_phone,
                        fold,
                    },
                    true => Place {
                        order: before.or(at.map(|a| a as i32 + 1)),
                        is_hidden: at.is_none() || over.contains(&name),
                        is_held: held_name.as_ref() == Some(&name),
                        is_open,
                        is_on_phone,
                        fold,
                    },
                    false => Place {
                        order: before,
                        is_hidden: item.is("hidden")
                            || is_left_out
                            || over.contains(&name)
                            || idle.contains(&name),
                        is_held: !item.is_common() && held_name.as_ref() == Some(&name),
                        is_open,
                        is_on_phone,
                        fold,
                    },
                };
                if item.place == place {
                    continue;
                }
                item.place = place;
                item.patch(em, daemon)?;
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
                    true => bar.patch_root(em, &[], |em| bar.draw_more(em))?,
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
        paged: HashSet<String>,
    ) -> io::Result<()> {
        let is_new = self.paged != paged;
        self.paged = paged;
        let mut changed = Vec::new();
        for (id, bar) in &mut self.bars {
            let has_toggle = || bar.items.iter().any(|i| i.props.contains_key("toggles"));
            if is_new && has_toggle() {
                changed.push(id.clone());
            }
            let head = heads.remove(id).unwrap_or_default();
            if bar.head != head {
                bar.head = head;
                // It is another page, unless that is what was found while someone types. Many apps have another title then.
                if !bar.is_typing {
                    bar.unfolded = None;
                }
                if changed.last() != Some(id) {
                    changed.push(id.clone());
                }
            }
        }
        changed
            .iter()
            .try_for_each(|id| self.arrange(&mut *out, daemon, id))
    }

    /// Someone has pressed the button of a field, or an app has given the focus to one that is folded.
    fn unfold(&mut self, out: Out, daemon: &mut Daemon, field: &str) -> io::Result<()> {
        let bar = self.places.get(field).and_then(|b| self.bars.get_mut(b));
        if let Some(bar) = bar {
            bar.unfolded = Some(field.to_owned());
            bar.is_typing = true;
        }
        self.arrange_around(out, daemon, field)
    }

    /// Have a button for the field again that has all of a toolbar. What is in the field stays there.
    fn fold(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        id: &str,
        seat: Option<Prop>,
    ) -> io::Result<()> {
        let Some(bar) = self.bars.get_mut(id) else {
            return Ok(());
        };
        let Some(field) = bar.unfolded.take() else {
            return Ok(());
        };
        if std::mem::take(&mut bar.is_typing) {
            let part = format!("{}-root", expansion_prefix(&field));
            let props: Vec<Prop> = seat.into_iter().chain([Prop::flag("inside")]).collect();
            frame(&mut *out, |em| em.message("blur", &part, &props))?;
        }
        self.arrange(out, daemon, id)
    }

    /// Someone goes to another page of an app with something that doesn't take the focus from a field, such as a tab.
    pub fn fold_all(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        app: &str,
        props: &[Prop],
    ) -> io::Result<()> {
        let is_of_app = |id: &String| id.split_once(':').is_some_and(|(a, _)| a == app);
        let bars = self.bars.iter().filter(|(_, b)| b.unfolded.is_some());
        let bars: Vec<String> = bars.map(|(id, _)| id.clone()).filter(is_of_app).collect();
        let seat = || get(props, "seat").map(|s| Prop::val("seat", s.to_owned()));
        bars.iter()
            .try_for_each(|id| self.fold(&mut *out, daemon, id, seat()))
    }

    /// Something about a thing in a toolbar, not the toolbar itself
    fn on_item(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        kind: &str,
        (id, part): (&str, &str),
        props: &[Prop],
    ) -> io::Result<Answer> {
        let bar = self.places.get(id).and_then(|b| self.bars.get_mut(b));
        match (kind, part) {
            ("resize", _) => self.measure(out, daemon, id, props)?,
            ("press", UNFOLD) => {
                self.unfold(&mut *out, daemon, id)?;
                // The field is that of the app, and another daemon draws it. Only the compositor knows what is in there.
                let seat = get(props, "seat").map(|s| Prop::val("seat", s.to_owned()));
                let props: Vec<Prop> = seat.into_iter().chain([Prop::flag("inside")]).collect();
                let part = format!("{}-root", expansion_prefix(id));
                frame(out, |em| em.message("focus", &part, &props))?;
            }
            ("focus", "root") => match bar {
                Some(bar) if bar.unfolded.as_deref() == Some(id) => bar.is_typing = true,
                _ => self.unfold(out, daemon, id)?,
            },
            ("blur", "root") => {
                if let Some(bar) = bar.filter(|b| b.unfolded.as_deref() == Some(id)) {
                    bar.is_typing = false;
                }
            }
            _ => return Ok(false.into()),
        }
        Ok(true.into())
    }

    /// The `navigation-view` that a button goes back in, if it is one of those in toolbars. While a field is unfolded, it
    /// is only about that.
    pub fn page_behind(&self, button: &str) -> Option<String> {
        let (id, part) = self.owner_of(button)?;
        self.page_behind_bar(&id).filter(|_| part == GO_BACK)
    }

    /// The same for a toolbar whose button is one of the platform
    pub fn page_behind_bar(&self, bar: &str) -> Option<String> {
        let bar = self.bars.get(bar)?;
        bar.head.back.clone().filter(|_| bar.unfolded.is_none())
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
        // While a field is folded or has everything, that says nothing about how wide it is otherwise.
        let item = item.filter(|i| i.fold() == Fold::Never);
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
    ) -> io::Result<Answer> {
        if id.is_empty() {
            if let Some(setting) = part.strip_prefix("set-").filter(|_| kind == "change") {
                return self.on_setting(out, daemon, setting, props);
            }
            if part == LOOK_PART {
                return Ok(true.into());
            }
            return self.on_dialog(out, daemon, kind, part, props);
        }
        let Some(bar) = self.bars.get_mut(id) else {
            let item = (id.as_str(), part.as_str());
            return self.on_item(out, daemon, kind, item, props);
        };
        let seat = get(props, "seat").map(|s| Prop::val("seat", s.to_owned()));
        match (kind, part.as_str()) {
            ("resize", "row") => {
                let width = get(props, "width").and_then(number).unwrap_or(0.0);
                bar.beside = if bar.has_more { bar.more() } else { 0.0 };
                bar.width = width + bar.beside;
                self.arrange(out, daemon, id)?;
            }
            // While it goes away, it has no size.
            ("resize", "end") => {
                let width = get(props, "width").and_then(number).unwrap_or(0.0);
                if width > 0.0 && bar.more_width != Some(width) {
                    bar.more_width = Some(width);
                    if bar.beside > 0.0 {
                        bar.width += bar.more() - bar.beside;
                        bar.beside = bar.more();
                    }
                    self.arrange(out, daemon, id)?;
                }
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
                        let has_captions = toolbar::shows_captions(false);
                        for (name, label, is_it) in [
                            ("captions", tr!("Icon and Text"), has_captions),
                            ("icons", tr!("Icon Only"), !has_captions),
                        ] {
                            // There is no space for names on a phone.
                            if bar.is_on_phone() {
                                break;
                            }
                            let mut item =
                                vec![Prop::val("label", label), Prop::val("type", "radio")];
                            item.extend(is_it.then(|| Prop::flag("checked")));
                            em.upsert("menu-item", &bar.part(name), &item)?;
                        }
                        if !bar.is_on_phone() {
                            let line = [Prop::val("type", "separator")];
                            em.upsert("menu-item", &bar.part("look-line"), &line)?;
                        }
                        let label = [Prop::val("label", tr!("Customize Toolbar…"))];
                        em.upsert("menu-item", &bar.part("customize"), &label)
                    })
                })?;
            }
            ("press", GO_BACK) | ("back", "root") if bar.unfolded.is_some() => {
                self.fold(out, daemon, id, seat)?;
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
                    .map(|i| (i.kind == "button-group", self.buttons_of(i)))
                    .filter(|(_, b)| !b.is_empty())
                    .collect();
                frame(out, |em| {
                    em.upsert_with("popup", &bar.part("over"), &popup, |em| {
                        for (n, (is_group, group)) in groups.iter().enumerate() {
                            // Buttons that are on their own have none between them.
                            if n > 0 && (*is_group || groups[n - 1].0) {
                                let line = [Prop::val("type", "separator")];
                                em.upsert("menu-item", &bar.part(&format!("line{n}")), &line)?;
                            }
                            for button in group {
                                draw_entry(em, daemon, bar, button)?;
                            }
                        }
                        Ok(())
                    })
                })?;
            }
            ("activate", "captions" | "icons") => {
                let look = if part == "captions" {
                    "labels"
                } else {
                    "icons"
                };
                frame(out, |em| {
                    // It is about all toolbars, and whoever draws anything hears about it from the settings.
                    let setting = [
                        Prop::val("domain", "appearance"),
                        Prop::val("key", "toolbar-look"),
                        Prop::val("default", ""),
                    ];
                    em.upsert("setting", LOOK, &setting)?;
                    em.message("set", LOOK, &[Prop::val("value", look)])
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
                    let asked = byo_kit::opening::asked_by(props);
                    frame(out, |em| em.event("press", seq, &button, &asked))?;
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
    // As it is on the button
    if let Some(icon) = button.props.get("icon") {
        props.extend([Prop::val("icon", icon.clone()), Prop::flag("accent")]);
    }
    let is_set = |name: &str| button.props.get(name).is_some_and(|v| v != "false");
    if is_set("selected") {
        props.extend([Prop::val("type", "radio"), Prop::flag("checked")]);
    } else if is_set("pressed") {
        props.extend([Prop::val("type", "checkbox"), Prop::flag("checked")]);
    }
    let local = id.rsplit(':').next().unwrap_or(id);
    em.upsert("menu-item", &bar.part(&format!("do-{local}")), &props)
}

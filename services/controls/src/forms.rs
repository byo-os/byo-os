//! Controls with one value: `switch`, `radio-group`, `segmented`, `tabs`, `stepper` and
//! `progress-bar`, and the `share-bar`. See `CONTROLS.md`.

use std::collections::{HashMap, HashSet};
use std::io::{self, Write};

use byo::emitter::Emitter;
use byo::protocol::Prop;
use byo_kit::native::Native;
use byo_kit::tr;

use crate::aria;
use crate::expand::{control_height, control_text};
use crate::keys;
use crate::state::{Daemon, expansion_prefix, number};

#[path = "choice.rs"]
mod choice;
#[path = "widgets.rs"]
mod widgets;

const KINDS: [&str; 7] = [
    "switch",
    "radio-group",
    "segmented",
    "tabs",
    "stepper",
    "progress-bar",
    "share-bar",
];

/// How long something has to be held until it repeats, and how fast that is
const HOLD: u64 = 400;
const REPEAT: u64 = 60;

/// How long a bar without a value takes to get to the other side
const SWEEP: u64 = 1100;

/// What a switch is, which is up to the theme
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum SwitchLook {
    /// With a knob that goes from one side to the other
    #[default]
    Slide,
    /// A button with a light, which stays down
    Button,
    /// Two radio buttons, On and Off. Systems had nothing that slides before phones came.
    Radios,
    /// The same as two buttons that touch each other
    Segments,
    /// A checkbox without a text of its own
    Check,
}

impl SwitchLook {
    pub fn parse(name: &str) -> Self {
        match name {
            "button" => Self::Button,
            "radio" => Self::Radios,
            "segmented" => Self::Segments,
            "check" => Self::Check,
            _ => Self::Slide,
        }
    }
}

#[derive(Default)]
struct Form {
    kind: String,
    prefix: String,
    props: HashMap<String, String>,
    /// Unless the app says it itself
    value: String,
    /// The part that the pointer is on
    hover: Option<String>,
    /// The part of a stepper that is held, and for whom
    held: Option<(String, Option<Prop>)>,
    has_focus: bool,
    /// It was reached with a controller, and the compositor shows that around it.
    is_directed: bool,
    /// Where the light of a bar without a value is
    is_at_end: bool,
    /// It is made in the other way that a theme can want: tabs that stick out of the page, and a stepper with its
    /// buttons above each other.
    is_themed: bool,
    /// Tabs are as wide as their page in the theme.
    is_wide: bool,
    /// What switches are in the theme
    switch_look: SwitchLook,
    /// Such a switch is held now.
    is_pressed: bool,
    /// A bar is filled with whole blocks, each as wide as this with the gap after it.
    block: Option<f64>,
    /// How much room there is for those
    room: Option<f64>,
    /// The options have no space next to each other, so they are in a menu, which can be open.
    is_menu: bool,
    is_open: bool,
    /// The values in that menu, as the options can be others by the time that one is chosen
    offered: Vec<String>,
    /// Which widget of the platform it is, if it is one
    native: Option<&'static str>,
}

#[derive(Default)]
pub struct Forms {
    forms: HashMap<String, Form>,
    /// By the start of the IDs of their parts
    prefixes: HashMap<String, String>,
    /// Those that the theme wants to be made in another way
    themed: HashSet<&'static str>,
    /// All tabs are as wide as their pages.
    wide_tabs: bool,
    switch_look: SwitchLook,
    /// See [`Form::block`]
    block: Option<f64>,
    native: Native,
}

pub type Out<'a> = &'a mut dyn Write;
pub type Em = Emitter<Vec<u8>>;

pub fn class(class: impl Into<String>) -> Prop {
    Prop::val("class", class.into())
}

pub fn text(em: &mut Em, id: &str, content: &str, look: &str) -> io::Result<()> {
    let props = [Prop::val("content", content.to_owned()), class(look)];
    em.upsert("text", id, &props)
}

/// One part of a `share-bar`
struct Share<'a> {
    amount: f64,
    color: &'static str,
    label: &'a str,
}

/// `apps=120 blue Apps`, without the start: how much, in which color, and what it is called
fn shares<'a>(options: &[(&'a str, &'a str)]) -> Vec<Share<'a>> {
    let colors = [
        "blue", "orange", "purple", "green", "pink", "yellow", "teal", "red",
    ];
    let shares = options.iter().enumerate().map(|(i, (_, text))| {
        let (amount, rest) = text.split_once(' ').unwrap_or((text, ""));
        let (color, label) = rest.split_once(' ').unwrap_or((rest, ""));
        // They can be told apart by people who see colors differently, on light and on dark.
        let color = match if color.is_empty() || color == "auto" {
            colors[i % 8]
        } else {
            color
        } {
            "orange" => "bg-amber-500",
            "purple" => "bg-violet-500",
            "green" => "bg-emerald-500",
            "pink" => "bg-pink-400",
            "yellow" => "bg-yellow-300",
            "teal" => "bg-teal-300",
            "red" => "bg-red-500",
            "gray" => "bg-fg-faint",
            "accent" => "bg-accent",
            _ => "bg-sky-500",
        };
        let amount = number(amount)
            .filter(|a| a.is_finite())
            .unwrap_or(0.0)
            .max(0.0);
        Share {
            amount,
            color,
            label,
        }
    });
    shares.collect()
}

/// Which option something is a part of. A control is told about what is in it, where only the option has a meaning.
fn option_in(target: Option<&str>, prefix: &str) -> Option<usize> {
    let target = target?;
    let target = target.rsplit(':').next().unwrap_or(target);
    let index = target.strip_prefix(prefix)?;
    let index = index.trim_start_matches(|c: char| !c.is_ascii_digit());
    index.parse().ok()
}

/// As few digits as there can be
pub fn show(value: f64) -> String {
    let text = format!("{value:.6}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0" } else { text }.to_owned()
}

impl Form {
    fn get(&self, name: &str) -> &str {
        self.props.get(name).map_or("", String::as_str)
    }

    fn is(&self, name: &str) -> bool {
        self.props.get(name).is_some_and(|v| v != "false")
    }

    fn part(&self, name: &str) -> String {
        format!("{}-{name}", self.prefix)
    }

    fn is_on(&self) -> bool {
        match self.props.get("checked") {
            Some(value) => value != "false",
            None => self.value == "true",
        }
    }

    /// The values and what they are called
    fn options(&self) -> Vec<(&str, &str)> {
        let lines = self.get("options").lines().filter(|l| !l.is_empty());
        lines.map(|l| l.split_once('=').unwrap_or((l, l))).collect()
    }

    fn value(&self) -> &str {
        self.props.get("value").unwrap_or(&self.value)
    }

    /// Which option it is. In `segmented` and `tabs`, there always is one.
    fn chosen(&self) -> Option<usize> {
        let at = self.options().iter().position(|(v, _)| *v == self.value());
        at.or_else(|| matches!(self.kind.as_str(), "segmented" | "tabs").then_some(0))
    }

    fn number(&self, name: &str) -> Option<f64> {
        self.props.get(name).and_then(|v| number(v))
    }

    fn amount(&self) -> f64 {
        number(self.value()).unwrap_or(self.number("min").unwrap_or(0.0))
    }

    /// Where a stepper is after `steps` more, if that is somewhere else
    fn stepped(&self, steps: f64) -> Option<f64> {
        let step = self.number("step").filter(|s| *s > 0.0).unwrap_or(1.0);
        let min = self.number("min").unwrap_or(f64::MIN);
        let max = self.number("max").unwrap_or(f64::MAX).max(min);
        let new = (self.amount() + steps * step).clamp(min, max);
        (new != self.amount()).then_some(new)
    }

    /// What shows that it has the focus
    fn ring(&self) -> &'static str {
        match self.has_focus && !self.is_directed && !self.is("disabled") {
            true => "skin-focus-ring",
            false => "",
        }
    }

    fn is_hovered(&self, part: &str) -> bool {
        self.hover.as_deref() == Some(part) && !self.is("disabled")
    }

    /// Something that can be pressed, and be used with keys
    fn active(&self, look: String) -> Vec<Prop> {
        let mut props = vec![class(look)];
        if !self.is("disabled") {
            let events = "pointerdown, pointerenter, pointerleave, keydown, focus, blur";
            // A button only does something when it is released.
            let more = match self.look() == Some(SwitchLook::Button) {
                true => ", pointerup, click",
                false => "",
            };
            props.extend([Prop::val("events", format!("{events}{more}"))]);
            props.extend(keys::focusable(self.kind != "switch"));
        } else if self.has_focus {
            props.push(Prop::val("events", "focus, blur"));
        }
        let label = self.props.get("aria-label");
        let label = label.or(self.props.get("label").filter(|_| self.kind != "switch"));
        if let Some(name) = label.filter(|l| !l.is_empty()) {
            props.push(Prop::val("aria-label", name.clone()));
        }
        props.extend(self.meaning());
        props
    }

    /// What it is called in ARIA, and in which state it is
    fn meaning(&self) -> Vec<Prop> {
        let mut props = match self.kind.as_str() {
            "switch" => vec![
                aria::role("switch"),
                aria::state("aria-checked", self.is_on()),
            ],
            "radio-group" | "segmented" => vec![aria::role("radiogroup")],
            "tabs" => vec![aria::role("tablist")],
            "stepper" => {
                let range = aria::range(self.amount(), self.number("min"), self.number("max"));
                std::iter::once(aria::role("spinbutton"))
                    .chain(range)
                    .collect()
            }
            _ => Vec::new(),
        };
        props.extend(aria::disabled(self.is("disabled")));
        props
    }

    /// The same for one of the options
    fn option_meaning(&self, is_chosen: bool) -> [Prop; 2] {
        match self.kind.as_str() {
            "tabs" => [aria::role("tab"), aria::state("aria-selected", is_chosen)],
            _ => [aria::role("radio"), aria::state("aria-checked", is_chosen)],
        }
    }

    fn draw(&self, em: &mut Em) -> io::Result<()> {
        if let Some(widget) = self.native.filter(|_| self.kind != "tabs") {
            return em.upsert("native", &self.part("root"), &self.native_props(widget));
        }
        match self.kind.as_str() {
            "switch" => self.draw_switch(em),
            "radio-group" => self.draw_radios(em),
            "segmented" if self.is_menu => self.draw_menu(em, self.get("class")),
            "segmented" => self.draw_segments(em, "root", self.get("class")),
            "tabs" => self.draw_tabs(em),
            "stepper" => self.draw_stepper(em),
            "progress-bar" => self.draw_progress(em),
            _ => self.draw_shares(em),
        }
    }

    fn faint(&self) -> &'static str {
        if self.is("disabled") {
            "skin-control-disabled"
        } else {
            ""
        }
    }

    /// What a switch is here. Next to a text of its own, On and Off would make no sense, so it is a checkbox then.
    fn look(&self) -> Option<SwitchLook> {
        let has_label = !self.get("label").is_empty();
        (self.kind == "switch").then_some(match self.switch_look {
            // Our themes don't matter for it.
            _ if self.native.is_some() => SwitchLook::Slide,
            SwitchLook::Radios | SwitchLook::Segments if has_label => SwitchLook::Check,
            look => look,
        })
    }

    /// Whether it is a switch with a part for On and another one for Off
    fn is_pair(&self) -> bool {
        matches!(self.look(), Some(SwitchLook::Radios | SwitchLook::Segments))
    }

    /// Those two are drawn like other controls with options.
    fn draw_pair(&self, em: &mut Em, kind: &str) -> io::Result<()> {
        let kept = ["class", "aria-label", "disabled"];
        let kept = kept
            .into_iter()
            .filter_map(|name| Some((name, self.props.get(name)?)));
        let mut props: HashMap<String, String> = kept
            .map(|(name, value)| (name.to_owned(), value.clone()))
            .collect();
        let options = format!("true={}\nfalse={}", tr!("On"), tr!("Off"));
        for (name, value) in [("options", &*options), ("inline", ""), ("size", "sm")] {
            props.insert(name.to_owned(), value.to_owned());
        }
        let pair = Form {
            kind: kind.to_owned(),
            prefix: self.prefix.clone(),
            props,
            value: self.is_on().to_string(),
            hover: self.hover.clone(),
            has_focus: self.has_focus,
            is_directed: self.is_directed,
            ..Form::default()
        };
        pair.draw(em)
    }

    /// The classes of the two parts of a switch, whichever kind the theme wants: of what is around, and
    /// of what is in it.
    fn switch_looks(&self) -> (String, String) {
        if self.look() == Some(SwitchLook::Check) {
            let state = match (self.is_on(), self.is_hovered("root")) {
                (true, false) => "skin-checkbox-on",
                (true, true) => "skin-checkbox-on skin-checkbox-on-hover",
                (false, true) => "skin-checkbox-hover",
                (false, false) => "",
            };
            let around = format!(
                "w-check h-check shrink-0 flex items-center justify-center skin-checkbox {state} {}",
                self.ring()
            );
            let sign = match self.is_on() {
                true => "shrink-0 skin-checkbox-sign",
                false => "hidden",
            };
            return (around, sign.to_owned());
        }
        if self.look() == Some(SwitchLook::Button) {
            let is_on = self.is_on();
            let on = if is_on { "skin-switch-button-on" } else { "" };
            let pressed = match self.is_pressed {
                true => "skin-switch-button-pressed",
                false => "",
            };
            let lit = if is_on { "skin-switch-led-on" } else { "" };
            let button = format!(
                "relative w-9 h-5 shrink-0 flex items-center justify-center skin-switch-button \
                 {on} {pressed} {}",
                self.ring().replace("focus-ring", "button-focus")
            );
            return (button, format!("w-2 h-2 shrink-0 skin-switch-led {lit}"));
        }
        let is_hovered = self.is_hovered("root");
        let state = match (self.is_on(), is_hovered) {
            (true, false) => "skin-switch-on",
            (true, true) => "skin-switch-on skin-switch-on-hover",
            (false, false) => "",
            (false, true) => "skin-switch-hover",
        };
        let track = format!(
            "relative w-9 h-5 shrink-0 skin-switch {state} {}",
            self.ring()
        );
        let place = match self.is_on() {
            true => "translate-start-4",
            false => "translate-start-0",
        };
        let on = match self.is_on() {
            true => " skin-switch-knob-on",
            false => "",
        };
        let knob = format!("absolute start-[2px] top-[2px] w-4 h-4 {place} skin-switch-knob{on}");
        (track, knob)
    }

    fn draw_switch(&self, em: &mut Em) -> io::Result<()> {
        match self.look() {
            Some(SwitchLook::Radios) => return self.draw_pair(em, "radio-group"),
            Some(SwitchLook::Segments) => return self.draw_pair(em, "segmented"),
            _ => {}
        }
        let (track, knob) = self.switch_looks();
        let look = format!(
            "flex-row items-center gap-group rounded-full {} {}",
            self.faint(),
            self.get("class")
        );
        em.upsert_with("view", &self.part("root"), &self.active(look), |em| {
            em.upsert_with("view", &self.part("track"), &[class(track)], |em| {
                em.upsert("view", &self.part("knob"), &[class(knob)])
            })?;
            match self.get("label") {
                "" => Ok(()),
                label => text(em, &self.part("label"), label, "text-sm skin-control-label"),
            }
        })
    }

    fn draw_radios(&self, em: &mut Em) -> io::Result<()> {
        let direction = match self.is("inline") {
            true => "flex-row flex-wrap gap-x-4 gap-y-group",
            false => "flex-col gap-group",
        };
        let look = format!("flex {direction} {} {}", self.faint(), self.get("class"));
        let chosen = self.chosen();
        em.upsert_with("view", &self.part("root"), &self.active(look), |em| {
            for (i, (_, label)) in self.options().iter().enumerate() {
                let is_chosen = chosen == Some(i);
                let part = format!("option{i}");
                let is_hovered = self.is_hovered(&part);
                let state = match (is_chosen, is_hovered) {
                    (true, false) => "skin-radio-on",
                    (true, true) => "skin-radio-on skin-radio-on-hover",
                    (false, true) => "skin-radio-hover",
                    _ => "",
                };
                // Without one that is chosen, the first one is where the keys begin.
                let has_ring = is_chosen || chosen.is_none() && i == 0;
                let ring = if has_ring { self.ring() } else { "" };
                let [role, checked] = self.option_meaning(is_chosen);
                let props = [
                    class("flex-row items-center gap-group"),
                    Prop::val("events", "pointerenter, pointerleave"),
                    role,
                    checked,
                ];
                em.upsert_with("view", &self.part(&part), &props, |em| {
                    let look = format!(
                        "w-check h-check shrink-0 flex items-center justify-center skin-radio \
                         {state} {ring}"
                    );
                    em.upsert_with(
                        "view",
                        &self.part(&format!("ring{i}")),
                        &[class(look)],
                        |em| {
                            let look = if is_chosen {
                                "skin-radio-sign"
                            } else {
                                "hidden"
                            };
                            em.upsert("view", &self.part(&format!("dot{i}")), &[class(look)])
                        },
                    )?;
                    text(
                        em,
                        &self.part(&format!("label{i}")),
                        label,
                        "text-sm skin-control-label",
                    )
                })?;
            }
            Ok(())
        })
    }

    fn draw_segments(&self, em: &mut Em, root: &str, more: &str) -> io::Result<()> {
        // Tabs are the same for us, but not for each theme.
        let (bar, item, name) = match self.kind == "tabs" {
            true => ("skin-tab-bar", "skin-tab", "skin-tab"),
            false => ("skin-segmented", "skin-segmented-item", "skin-segmented"),
        };
        let look = format!(
            "flex-row {} shrink-0 {bar} {} {} {more}",
            control_height(self.get("size")),
            self.ring(),
            self.faint(),
        );
        let chosen = self.chosen();
        // With `flex-1`, all are as wide as each other, but what is around them is only made as wide
        // as their paddings if it isn't told how wide to be.
        let is_wide = |c: &str| c == "flex-1" || (c.starts_with("w-") && c != "w-auto");
        let is_told = self.fills() || self.get("class").split_whitespace().any(is_wide);
        let grow = match is_told {
            true => "flex-1",
            false => "flex-auto",
        };
        let count = self.options().len();
        em.upsert_with("view", &self.part(root), &self.active(look), |em| {
            for (i, (_, label)) in self.options().iter().enumerate() {
                let part = format!("option{i}");
                let state = match (chosen == Some(i), self.is_hovered(&part)) {
                    (true, _) => "-selected",
                    (_, true) => "-hover",
                    _ => "",
                };
                let skins = |base: &str, part: &str| match state {
                    "" => base.to_owned(),
                    _ => format!("{base} {name}{part}{state}"),
                };
                // Those at the ends can have other corners, like the first and the last one of a group.
                let mut place = String::new();
                for (end, counts) in [("first", i == 0), ("last", i + 1 == count)] {
                    if counts {
                        place += &format!(" {name}-{end}");
                    }
                }
                let look = format!(
                    "{grow} items-center justify-center px-tab {}{place}",
                    skins(item, "")
                );
                let [role, checked] = self.option_meaning(chosen == Some(i));
                let props = [
                    class(look),
                    Prop::val("events", "pointerenter, pointerleave"),
                    role,
                    checked,
                ];
                em.upsert_with("view", &self.part(&part), &props, |em| {
                    let size = control_text(self.get("size"));
                    let label_skins = skins(&format!("{name}-label"), "-label");
                    let look = format!("{size} whitespace-nowrap {label_skins}");
                    text(em, &self.part(&format!("label{i}")), label, &look)
                })?;
            }
            Ok(())
        })
    }

    /// The view that tabs are in, and the one around it
    fn tab_looks(&self) -> [String; 2] {
        // The bar is drawn after the page, so that the tab that is chosen covers its line.
        let (root, top) = match self.is_themed {
            true => (
                "flex flex-col-reverse",
                "order-1 w-full flex-row shrink-0 ps-[2px] pe-2 -mb-[2px]",
            ),
            false if self.fills() => ("flex flex-col", "w-full flex-row shrink-0 pb-3"),
            false => (
                "flex flex-col",
                "w-full flex-row justify-center shrink-0 pb-3",
            ),
        };
        [format!("{root} {}", self.get("class")), top.to_owned()]
    }

    /// Whether the row of tabs takes all the space above the page. A menu in its place doesn't.
    pub(super) fn fills(&self) -> bool {
        self.is_wide && !self.is_themed && !self.is_menu && self.kind == "tabs"
    }

    /// All pages exist, so that they are as they were when someone comes back.
    fn page_class(&self, index: usize) -> Prop {
        class(match (self.chosen() == Some(index), self.is_themed) {
            (false, _) => "hidden",
            (true, false) => "w-full flex-1 min-h-0 flex-col",
            (true, true) => "w-full flex-1 min-h-0 flex-col skin-tab-page",
        })
    }

    fn draw_tab_bar(&self, em: &mut Em) -> io::Result<()> {
        if let Some(widget) = self.native {
            return em.upsert("native", &self.part("bar"), &self.native_props(widget));
        }
        match self.is_themed {
            _ if self.is_menu => self.draw_menu(em, ""),
            true => self.draw_folders(em),
            false if self.fills() => self.draw_segments(em, "bar", "w-full"),
            false => self.draw_segments(em, "bar", "max-w-full"),
        }
    }

    /// Tabs that stick out of the page. What is drawn of each is higher than the tab, and cut off, so it has
    /// no line where the page begins.
    fn draw_folders(&self, em: &mut Em) -> io::Result<()> {
        let height = control_height(self.get("size"));
        let look = format!(
            "flex-row {height} max-w-full min-w-0 shrink-0 skin-tab-bar {}",
            self.faint()
        );
        let chosen = self.chosen();
        em.upsert_with("view", &self.part("bar"), &self.active(look), |em| {
            for (i, (_, label)) in self.options().iter().enumerate() {
                let part = format!("option{i}");
                let is_chosen = chosen == Some(i);
                let state = match (is_chosen, self.is_hovered(&part)) {
                    (true, _) => "-selected",
                    (_, true) => "-hover",
                    _ => "",
                };
                let skins = |base: &str| match state {
                    "" => format!("skin-{base}"),
                    _ => format!("skin-{base} skin-{base}{state}"),
                };
                // The one that is chosen is larger, but what is after it stays where it is.
                let look = match is_chosen {
                    true => "-ms-[2px] ps-[11px] pe-[9px] skin-tab-front",
                    false => "my-[2px] px-[9px]",
                };
                let props = [
                    class(format!(
                        "relative min-w-0 flex items-center justify-center overflow-clip {look}"
                    )),
                    Prop::val("events", "pointerenter, pointerleave"),
                ];
                em.upsert_with("view", &self.part(&part), &props, |em| {
                    let look = "absolute left-0 right-0 top-0 -bottom-1 flex flex-row \
                                pointer-events-none";
                    em.upsert_with(
                        "view",
                        &self.part(&format!("shape{i}")),
                        &[class(look)],
                        |em| {
                            for (name, size) in [
                                ("left", "shrink-0"),
                                ("middle", "flex-1"),
                                ("right", "shrink-0"),
                            ] {
                                let skin = match name {
                                    "middle" => "tab".to_owned(),
                                    _ => format!("tab-{name}"),
                                };
                                let look = [class(format!("{size} h-full {}", skins(&skin)))];
                                em.upsert("view", &self.part(&format!("shape{i}{name}")), &look)?;
                            }
                            Ok(())
                        },
                    )?;
                    let ring = if is_chosen { self.ring() } else { "" };
                    let look = [class(format!("relative min-w-0 px-[3px] {ring}"))];
                    em.upsert_with("view", &self.part(&format!("box{i}")), &look, |em| {
                        let size = control_text(self.get("size"));
                        let look = format!("{size} whitespace-nowrap {}", skins("tab-label"));
                        text(em, &self.part(&format!("label{i}")), label, &look)
                    })
                })?;
            }
            Ok(())
        })
    }

    fn draw_tabs(&self, em: &mut Em) -> io::Result<()> {
        let [root, top] = self.tab_looks().map(|look| [class(look)]);
        em.upsert_with("view", &self.part("root"), &root, |em| {
            em.upsert_with("view", &self.part("top"), &top, |em| self.draw_tab_bar(em))?;
            for (i, (value, _)) in self.options().iter().enumerate() {
                let look = [self.page_class(i)];
                em.upsert_with("view", &self.part(&format!("page{i}")), &look, |em| {
                    em.slot_push(value)?;
                    em.pop()
                })?;
            }
            Ok(())
        })
    }

    fn draw_stepper(&self, em: &mut Em) -> io::Result<()> {
        let look = format!(
            "flex-row items-center {} shrink-0 overflow-clip skin-stepper {} {} {} {}",
            control_height(self.get("size")),
            match self.is("disabled") {
                true => "skin-stepper-disabled",
                false => "",
            },
            self.ring(),
            self.faint(),
            self.get("class")
        );
        em.upsert_with("view", &self.part("root"), &self.active(look), |em| {
            // There can be a field next to it that shows the number.
            let is_plain = self.is("plain");
            if self.is_themed {
                if !is_plain {
                    self.draw_amount(em, "h-full skin-stepper-value")?;
                }
                let look = [class("w-4 h-full shrink-0 flex-col skin-stepper-side")];
                return em.upsert_with("view", &self.part("side"), &look, |em| {
                    self.draw_step(em, "more", 1.0)?;
                    self.draw_step(em, "less", -1.0)
                });
            }
            self.draw_step(em, "less", -1.0)?;
            if !is_plain {
                self.draw_amount(em, "")?;
            }
            self.draw_step(em, "more", 1.0)
        })
    }

    /// The number of a stepper
    fn draw_amount(&self, em: &mut Em, more: &str) -> io::Result<()> {
        let look = format!("flex-1 min-w-10 px-1 items-center justify-center {more}");
        em.upsert_with("view", &self.part("box"), &[class(look)], |em| {
            let value = format!("{}{}", show(self.amount()), self.get("unit"));
            let look = format!(
                "{} text-fg whitespace-nowrap",
                control_text(self.get("size"))
            );
            text(em, &self.part("value"), &value, &look)
        })
    }

    /// One of the buttons of a stepper
    fn draw_step(&self, em: &mut Em, part: &str, steps: f64) -> io::Result<()> {
        let is_possible = self.stepped(steps).is_some();
        let back = match (is_possible, self.is_hovered(part)) {
            (true, true) => "skin-stepper-button-hover",
            _ => "",
        };
        let size = match self.is_themed {
            true => "w-full flex-1 min-h-0",
            false => "w-7 phone:w-11 h-full shrink-0",
        };
        let props = [
            class(format!(
                "relative {size} items-center justify-center skin-stepper-button {back}"
            )),
            Prop::val(
                "events",
                "pointerdown, pointerup, lostpointercapture, pointerenter, pointerleave",
            ),
        ];
        let line = self.part(&format!("{part}line"));
        em.upsert_with("view", &self.part(part), &props, |em| {
            if self.is_themed {
                let direction = if steps < 0.0 { "down" } else { "up" };
                let disabled = match is_possible {
                    true => "",
                    false => "skin-stepper-arrow-disabled",
                };
                let look = format!(
                    "shrink-0 skin-stepper-arrow skin-stepper-arrow-{direction} {disabled}"
                );
                return em.upsert("view", &line, &[class(look)]);
            }
            let sign = match is_possible {
                true => "skin-stepper-sign",
                false => "skin-stepper-sign skin-stepper-sign-disabled",
            };
            let look = format!("w-[10px] h-[1.5px] {sign}");
            em.upsert("view", &line, &[class(look)])?;
            if steps < 0.0 {
                return Ok(());
            }
            let look = format!("absolute w-[1.5px] h-[10px] {sign}");
            em.upsert("view", &format!("{line}2"), &[class(look)])
        })
    }

    fn done(&self) -> Option<f64> {
        let max = self.number("max").filter(|m| *m > 0.0).unwrap_or(1.0);
        Some((self.number("value")? / max).clamp(0.0, 1.0))
    }

    /// What is above a bar
    fn draw_header(&self, em: &mut Em) -> io::Result<()> {
        let (label, detail) = (self.get("label"), self.get("detail"));
        if label.is_empty() && detail.is_empty() {
            return Ok(());
        }
        let look = [class("flex-row justify-between gap-group")];
        em.upsert_with("view", &self.part("header"), &look, |em| {
            text(em, &self.part("label"), label, "text-sm text-fg")?;
            text(em, &self.part("detail"), detail, "text-sm text-fg-muted")
        })
    }

    /// The parts of a whole next to each other. What is left of `total` is empty.
    fn draw_shares(&self, em: &mut Em) -> io::Result<()> {
        let shares = shares(&self.options());
        let sum: f64 = shares.iter().map(|s| s.amount).sum();
        let total = self.number("total").unwrap_or(0.0).max(sum);
        let is_active = self.is("selectable") && !self.is("disabled");
        let chosen = self.chosen();
        let faint = |i| match chosen {
            Some(c) if c != i => "opacity-30",
            _ => "",
        };
        let look = format!("flex flex-col gap-2 {} {}", self.faint(), self.get("class"));
        em.upsert_with("view", &self.part("root"), &[class(look)], |em| {
            self.draw_header(em)?;
            let height = match self.get("size") {
                "sm" => "h-2",
                "lg" => "h-6",
                _ => "h-4",
            };
            let seen = |s: &Share| s.amount > 0.0;
            let (first, last) = (shares.iter().position(seen), shares.iter().rposition(seen));
            let has_rest = total > sum || sum == 0.0;
            let ends = |is_first: bool, is_last: bool| {
                let left = if is_first {
                    "rounded-s-full"
                } else {
                    "rounded-s-[3px]"
                };
                let right = if is_last {
                    "rounded-e-full"
                } else {
                    "rounded-e-[3px]"
                };
                format!("{left} {right}")
            };
            let look = format!("w-full {height} shrink-0 flex-row gap-[2px]");
            em.upsert_with("view", &self.part("track"), &[class(look)], |em| {
                for (i, share) in shares.iter().enumerate() {
                    let width = if total > 0.0 {
                        share.amount / total
                    } else {
                        0.0
                    };
                    // Even a small one can be seen.
                    let least = if seen(share) { "min-w-[4px]" } else { "hidden" };
                    let hover = if is_active { "hover:opacity-80" } else { "" };
                    let ends = ends(first == Some(i), last == Some(i) && !has_rest);
                    let look = format!(
                        "h-full shrink {ends} transition-all duration-300 {least} {hover} {} {}",
                        share.color,
                        faint(i)
                    );
                    let mut props = vec![
                        class(look),
                        Prop::val("width", format!("{:.2}%", width * 100.0)),
                    ];
                    if is_active {
                        props.push(Prop::val("events", "pointerdown"));
                        props.push(Prop::val("cursor", "pointer"));
                    }
                    em.upsert("view", &self.part(&format!("share{i}")), &props)?;
                }
                let look = match has_rest {
                    true => format!(
                        "h-full flex-1 min-w-0 bg-control {}",
                        ends(first.is_none(), true)
                    ),
                    false => "hidden".to_owned(),
                };
                em.upsert("view", &self.part("rest"), &[class(look)])
            })?;
            if !self.is("legend") {
                return Ok(());
            }
            let look = "w-full flex-row flex-wrap gap-x-4 gap-y-1";
            em.upsert_with("view", &self.part("legend"), &[class(look)], |em| {
                for (i, share) in shares.iter().enumerate() {
                    let look = format!("flex-row items-center gap-1.5 {}", faint(i));
                    let mut props = vec![class(look)];
                    if is_active {
                        props.push(Prop::val("events", "pointerdown"));
                        props.push(Prop::val("cursor", "pointer"));
                    }
                    let id = |part: &str| self.part(&format!("{part}{i}"));
                    em.upsert_with("view", &id("key"), &props, |em| {
                        let look = format!(
                            "w-2.5 h-2.5 shrink-0 rounded-full rounded-always {}",
                            share.color
                        );
                        em.upsert("view", &id("dot"), &[class(look)])?;
                        text(em, &id("name"), share.label, "text-xs text-fg-muted")
                    })?;
                }
                Ok(())
            })
        })
    }

    fn draw_progress(&self, em: &mut Em) -> io::Result<()> {
        let look = format!("flex flex-col gap-1 {}", self.get("class"));
        let mut root = vec![class(look), aria::role("progressbar")];
        root.extend(
            self.done()
                .into_iter()
                .flat_map(|done| aria::range(done * 100.0, Some(0.0), Some(100.0))),
        );
        let label = ["aria-label", "label"].map(|name| self.get(name));
        let label = label.into_iter().find(|l| !l.is_empty());
        root.extend(label.map(|l| Prop::val("aria-label", l.to_owned())));
        em.upsert_with("view", &self.part("root"), &root, |em| {
            self.draw_header(em)?;
            let look = "w-full relative h-track overflow-clip skin-progress-track";
            em.upsert_with("view", &self.part("track"), &[class(look)], |em| {
                em.upsert("view", &self.part("rest"), &self.rest())?;
                let fill = |em: &mut Em| em.upsert("view", &self.part("fill"), &self.fill());
                if self.block.is_none() {
                    return fill(em);
                }
                let room = [class("w-full h-full"), Prop::val("events", "resize")];
                em.upsert_with("view", &self.part("room"), &room, fill)
            })
        })
    }

    /// How wide so much of a bar is, in whole blocks if the theme wants that
    fn width(&self, done: f64) -> Prop {
        let blocks = self.block.zip(self.room).filter(|_| done < 1.0);
        let width = blocks.map(|(block, room)| {
            let count = (done * room / block).round();
            let least = if done > 0.0 { 1.0 } else { 0.0 };
            show(count.max(least) * block)
        });
        Prop::val(
            "width",
            width.unwrap_or_else(|| format!("{:.1}%", done * 100.0)),
        )
    }

    /// What isn't done yet, for themes that leave a gap before it. All of it is there if nobody knows how far it is.
    fn rest(&self) -> [Prop; 2] {
        let look = "absolute top-0 end-0 h-full transition-all duration-300 skin-progress-rest";
        let start = format!("{:.1}%", self.done().unwrap_or_default() * 100.0);
        [class(look), Prop::val("start", start)]
    }

    fn fill(&self) -> [Prop; 2] {
        let skins = match self.get("state") {
            "error" => "skin-progress-fill skin-progress-fill-error",
            "paused" => "skin-progress-fill skin-progress-fill-paused",
            _ => "skin-progress-fill",
        };
        match self.done() {
            Some(done) => [
                // Blocks come one after the other.
                class(match self.block {
                    Some(_) => format!("h-full {skins}"),
                    None => format!("h-full transition-all duration-300 {skins}"),
                }),
                self.width(done),
            ],
            None => {
                // It is 40 % wide, so the other end is 1.5 times that away.
                let place = match self.is_at_end {
                    true => "motion-safe:start-[60%]",
                    false => "motion-safe:start-[0%] motion-reduce:start-[30%]",
                };
                let moves = "absolute motion-safe:transition-all duration-1000 ease-in-out";
                [
                    class(format!("h-full {moves} {place} {skins}")),
                    self.width(0.4),
                ]
            }
        }
    }

    /// Whether it moves by itself
    fn sweeps(&self) -> bool {
        self.kind == "progress-bar"
            && self.native.is_none()
            && self.done().is_none()
            && self.get("state").is_empty()
    }

    /// Begin to move by itself, or stop that, after something has changed.
    fn set_sweep(&self, em: &mut Em, has_swept: bool) -> io::Result<()> {
        let timer = self.part("sweep");
        match (has_swept, self.sweeps()) {
            (false, true) => arm(em, &timer, 50),
            (true, false) => em.destroy("timer", &timer),
            _ => Ok(()),
        }
    }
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

pub fn arm(em: &mut Em, id: &str, delay: u64) -> io::Result<()> {
    em.upsert("timer", id, &[Prop::val("delay", delay.to_string())])
}

impl Forms {
    pub fn is_ours(kind: &str) -> bool {
        KINDS.contains(&kind)
    }

    pub fn expand(
        &mut self,
        out: Out,
        seq: u64,
        id: &str,
        props: HashMap<String, String>,
    ) -> io::Result<()> {
        let kind = props.get("kind").cloned().unwrap_or_default();
        if self.forms.get(id).is_some_and(|f| f.kind != kind) {
            self.forms.remove(id);
        }
        let mut swept = false;
        let form = self.forms.entry(id.to_owned()).or_insert_with(|| {
            let first = ["default-value", "default-checked"];
            let first = first.into_iter().find_map(|name| props.get(name));
            let first = first.map(|v| if v.is_empty() { "true" } else { v });
            Form {
                kind,
                prefix: expansion_prefix(id),
                props: HashMap::new(),
                value: first.unwrap_or_default().to_owned(),
                hover: None,
                held: None,
                has_focus: false,
                is_directed: false,
                is_at_end: false,
                is_themed: false,
                is_wide: false,
                switch_look: self.switch_look,
                is_pressed: false,
                block: None,
                room: None,
                is_menu: false,
                is_open: false,
                offered: Vec::new(),
                native: None,
            }
        });
        form.block = self.block;
        form.is_themed = self.themed.contains(form.kind.as_str());
        form.is_wide = self.wide_tabs;
        form.switch_look = self.switch_look;
        if !form.props.is_empty() {
            swept = form.sweeps();
        }
        form.props = props;
        if form.is("disabled") {
            // Nobody says when the pointer leaves it, or lets go.
            (form.hover, form.held, form.is_pressed) = (None, None, false);
        }
        form.is_menu = form.wants_menu();
        form.native = form.widget(&self.native);
        // It is on a desktop now, or its options are others.
        let closes = form.is_open && !form.is_menu;
        self.prefixes.insert(form.prefix.clone(), id.to_owned());
        frame(out, |em| {
            let mut inside = Emitter::new(Vec::new());
            form.draw(&mut inside)?;
            em.expanded_with(seq, |em| em.raw(&inside.into_inner()))?;
            if closes {
                form.close_menu(em)?;
                form.is_open = false;
            }
            form.set_sweep(em, swept)
        })
    }

    /// What the theme says about switches
    pub fn set_look(&mut self, out: Out, kind: &'static str, is_themed: bool) -> io::Result<()> {
        let is_new = match is_themed {
            true => self.themed.insert(kind),
            false => self.themed.remove(kind),
        };
        if !is_new {
            return Ok(());
        }
        let forms = self.forms.values_mut().filter(|f| f.kind == kind);
        frame(out, |em| {
            for form in forms {
                form.is_themed = is_themed;
                form.draw_differently(em)?;
            }
            Ok(())
        })
    }

    pub fn set_wide_tabs(&mut self, out: Out, is_wide: bool) -> io::Result<()> {
        if std::mem::replace(&mut self.wide_tabs, is_wide) == is_wide {
            return Ok(());
        }
        let forms = self.forms.values_mut().filter(|f| f.kind == "tabs");
        frame(out, |em| {
            for form in forms {
                form.is_wide = is_wide;
                form.draw_differently(em)?;
            }
            Ok(())
        })
    }

    pub fn set_switches(&mut self, out: Out, look: SwitchLook) -> io::Result<()> {
        if std::mem::replace(&mut self.switch_look, look) == look {
            return Ok(());
        }
        let forms = self.forms.values_mut().filter(|f| f.kind == "switch");
        frame(out, |em| {
            for form in forms {
                form.switch_look = look;
                form.is_pressed = false;
                form.draw_differently(em)?;
            }
            Ok(())
        })
    }

    /// How wide the blocks are that the theme wants bars to be filled with, if any
    pub fn set_block(&mut self, out: Out, block: Option<f64>) -> io::Result<()> {
        let block = block.filter(|b| *b >= 1.0);
        if self.block == block {
            return Ok(());
        }
        self.block = block;
        let forms = self.forms.values_mut().filter(|f| f.kind == "progress-bar");
        frame(out, |em| {
            for form in forms {
                form.block = block;
                form.room = None;
                if form.native.is_some() {
                    continue;
                }
                form.draw_progress(em)?;
                if block.is_none() {
                    em.destroy("view", &form.part("room"))?;
                }
            }
            Ok(())
        })
    }

    /// The switches that are directly in something, such as a row
    pub fn switches_in(&self, id: &str) -> Vec<String> {
        let all = self.forms.iter();
        let inside = all.filter(|(_, f)| f.kind == "switch" && f.get("in") == id);
        inside.map(|(id, _)| id.clone()).collect()
    }

    /// The control that an object belongs to, and which part of it that is
    pub fn owner_of(&self, part: &str) -> Option<(String, String)> {
        let part = part.rsplit(':').next().unwrap_or(part);
        let mut dashes = part.match_indices('-').rev();
        dashes.find_map(|(at, _)| {
            let owner = self.prefixes.get(&part[..at])?;
            Some((owner.clone(), part[at + 1..].to_owned()))
        })
    }

    /// Returns whether it was handled.
    pub fn on_event(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        kind: &str,
        (id, part): &(String, String),
        props: &[Prop],
    ) -> io::Result<bool> {
        let get = |name: &str| {
            props.iter().find_map(|p| match p {
                Prop::Value { key, value } if key == name => Some(value.as_ref()),
                _ => None,
            })
        };
        let has = |name: &str| props.iter().any(|p| p.key() == name);
        let Some(form) = self.forms.get_mut(id) else {
            return Ok(false);
        };
        let seat = get("seat").map(|s| Prop::val("seat", s.to_owned()));
        if (kind, part.as_str()) == ("fire", "sweep") {
            if form.sweeps() {
                form.is_at_end = !form.is_at_end;
                frame(out, |em| {
                    em.patch("view", &form.part("fill"), &form.fill())?;
                    arm(em, &form.part("sweep"), SWEEP)
                })?;
            }
            return Ok(true);
        }
        if (kind, part.as_str()) == ("resize", "room") {
            form.room = get("width").and_then(number).filter(|w| *w > 0.0);
            frame(out, |em| em.patch("view", &form.part("fill"), &form.fill()))?;
            return Ok(true);
        }
        if (kind, part.as_str()) == ("close", "menu") {
            return frame(out, |em| {
                form.close_menu(em)?;
                form.is_open = false;
                form.draw_again(em)
            })
            .map(|()| true);
        }
        if form.is("disabled") && !matches!(kind, "focus" | "blur") {
            return Ok(false);
        }
        let opens = match kind {
            "pointerdown" => get("button").unwrap_or("0") == "0",
            "keydown" => matches!(get("key"), Some("Enter" | " ")),
            _ => false,
        };
        if form.is_menu && opens && form.native.is_none() {
            if form.is_open {
                return Ok(true);
            }
            form.is_open = true;
            let values = form
                .options()
                .into_iter()
                .map(|(value, _)| value.to_owned());
            form.offered = values.collect();
            return frame(out, |em| {
                form.draw_again(em)?;
                form.open_menu(em, seat)
            })
            .map(|()| true);
        }
        // What it is told to become
        let mut value = None;
        let mut hold = None;
        match (kind, part.as_str()) {
            ("pointerenter", part) => form.hover = Some(part.to_owned()),
            ("pointerleave", part) => {
                if form.hover.as_deref() == Some(part) {
                    form.hover = None;
                }
                form.is_pressed = false;
            }
            ("focus" | "blur", _) => {
                form.has_focus = kind == "focus";
                form.is_directed = byo_kit::props::has(props, "directional");
            }
            ("press" | "change", "root" | "bar") if form.native.is_some() => {
                value = form.wanted(props)
            }
            ("activate", part) => {
                let index = part.strip_prefix("pick").and_then(|i| i.parse().ok());
                let chosen = index.and_then(|i: usize| form.offered.get(i));
                value = chosen
                    .filter(|c| form.options().iter().any(|(v, _)| v == c))
                    .cloned();
            }
            ("pointerdown", _) if get("button").unwrap_or("0") != "0" => return Ok(false),
            ("pointerdown", part) => {
                match form.kind.as_str() {
                    "switch" if form.look() == Some(SwitchLook::Button) => form.is_pressed = true,
                    "switch" if form.is_pair() => {
                        value =
                            option_in(get("target"), &form.prefix).map(|i| (i == 0).to_string());
                    }
                    "switch" => value = Some((!form.is_on()).to_string()),
                    // Pressing it again chooses none.
                    "share-bar" => {
                        let index = part.trim_start_matches(|c: char| !c.is_ascii_digit());
                        let index = index.parse::<usize>().ok();
                        let option = index.and_then(|i| Some((i, form.options().get(i)?.0)));
                        let Some((i, name)) = option else {
                            return Ok(false);
                        };
                        let is_chosen = form.chosen() == Some(i);
                        value = Some(if is_chosen { "" } else { name }.to_owned());
                    }
                    "stepper" => {
                        // The root gets it as well if the button doesn't do anything with it.
                        let steps = match part {
                            "less" => -1.0,
                            "more" => 1.0,
                            _ => return Ok(false),
                        };
                        value = form.stepped(steps).map(show);
                        form.held = Some((part.to_owned(), seat.clone()));
                        hold = Some(HOLD);
                    }
                    _ => {
                        let index = option_in(get("target"), &form.prefix);
                        let option = index.and_then(|i| form.options().get(i).copied());
                        value = option.map(|(v, _)| v.to_owned());
                    }
                }
            }
            // On the button, or on the label of the row that the switch is in
            ("click", _) if form.kind == "switch" => {
                form.is_pressed = false;
                value = Some((!form.is_on()).to_string());
            }
            ("pointerup", _) if form.kind == "switch" => form.is_pressed = false,
            ("pointerup" | "lostpointercapture", _) => {
                form.held = None;
                return frame(out, |em| em.destroy("timer", &form.part("hold"))).map(|()| true);
            }
            ("fire", "hold") => {
                let Some((part, _)) = &form.held else {
                    return Ok(true);
                };
                value = form
                    .stepped(if part == "less" { -1.0 } else { 1.0 })
                    .map(show);
                hold = value.is_some().then_some(REPEAT);
            }
            ("keydown", _) if !["mod-ctrl", "mod-meta", "mod-alt"].into_iter().any(has) => {
                let key = get("key").unwrap_or_default();
                let step = match key {
                    "ArrowRight" | "ArrowDown" => 1,
                    "ArrowLeft" | "ArrowUp" => -1,
                    _ => 0,
                };
                match form.kind.as_str() {
                    // On is the first one.
                    "switch" if step != 0 && has("directional") => return Ok(false),
                    "switch" if step != 0 && form.is_pair() => value = Some((step < 0).to_string()),
                    "switch" if matches!(key, " " | "Enter") => {
                        value = Some((!form.is_on()).to_string());
                    }
                    "stepper" => {
                        let steps = match key {
                            "ArrowUp" | "ArrowRight" => 1.0,
                            "ArrowDown" | "ArrowLeft" => -1.0,
                            "PageUp" => 10.0,
                            "PageDown" => -10.0,
                            "Home" => f64::MIN,
                            "End" => f64::MAX,
                            _ => return Ok(false),
                        };
                        // Without a limit, there is no end to go to.
                        let limit = if steps < 0.0 { "min" } else { "max" };
                        if steps.abs() > 10.0 && form.number(limit).is_none() {
                            return Ok(false);
                        }
                        value = form.stepped(steps).map(show);
                    }
                    "radio-group" | "segmented" | "tabs" if step != 0 => {
                        let options = form.options();
                        let last = options.len() as i64 - 1;
                        let at = form.chosen().map_or(-step.max(0), |c| c as i64);
                        let option = options.get((at + step).clamp(0, last.max(0)) as usize);
                        value = option.map(|(v, _)| (*v).to_owned());
                    }
                    "radio-group" if key == " " && form.chosen().is_none() => {
                        value = form.options().first().map(|(v, _)| (*v).to_owned());
                    }
                    _ => return Ok(false),
                }
            }
            _ => return Ok(false),
        }
        let is_switch = form.kind == "switch";
        let old = match form.kind.as_str() {
            "switch" => form.is_on().to_string(),
            "stepper" => show(form.amount()),
            // Until someone has chosen, it is the first one.
            _ => match form.chosen() {
                Some(i) => form.options().get(i).map_or("", |o| o.0).to_owned(),
                None => String::new(),
            },
        };
        let value = value.filter(|v| *v != old);
        let seat = match kind {
            "fire" => form.held.as_ref().and_then(|h| h.1.clone()),
            _ => seat,
        };
        if let Some(value) = &value {
            form.value.clone_from(value);
        }
        frame(out, |em| {
            form.draw_again(em)?;
            if let Some(delay) = hold {
                arm(em, &form.part("hold"), delay)?;
            }
            if let Some(value) = value {
                let name = if is_switch { "checked" } else { "value" };
                let mut props = vec![Prop::val(name, value)];
                props.extend(seat);
                em.event("change", daemon.next_seq("change"), id, &props)?;
            }
            Ok(())
        })?;
        Ok(true)
    }

    /// Returns whether it was one of ours.
    pub fn destroy(&mut self, out: Out, id: &str) -> io::Result<bool> {
        let Some(form) = self.forms.remove(id) else {
            return Ok(false);
        };
        self.prefixes.remove(&form.prefix);
        if form.is_open {
            frame(out, |em| form.close_menu(em))?;
        }
        if form.sweeps() {
            frame(out, |em| em.destroy("timer", &form.part("sweep")))?;
        }
        Ok(true)
    }
}

impl Form {
    /// Draw it again, after the theme has changed how it is made, and remove what only the other way needs.
    fn draw_differently(&self, em: &mut Em) -> io::Result<()> {
        if self.native.is_some() && self.kind != "tabs" {
            return Ok(());
        }
        if self.kind == "tabs" {
            let [root, top] = self.tab_looks().map(|look| [class(look)]);
            em.patch("view", &self.part("root"), &root)?;
            em.patch("view", &self.part("top"), &top)?;
        }
        self.draw_again(em)?;
        if self.native.is_some() {
            return Ok(());
        }
        if self.kind == "switch" {
            let (kind, gone) = match self.is_pair() {
                true => ("view", ["track"].as_slice()),
                false => ("view", ["option0", "option1"].as_slice()),
            };
            return gone
                .iter()
                .try_for_each(|name| em.destroy(kind, &self.part(name)));
        }
        let gone = match (self.kind.as_str(), self.is_themed) {
            ("tabs", false) => {
                let each = |i: usize| [format!("shape{i}"), format!("box{i}")];
                (0..self.options().len()).flat_map(each).collect()
            }
            ("stepper", false) => vec!["side".to_owned()],
            ("stepper", true) => vec!["moreline2".to_owned()],
            _ => Vec::new(),
        };
        let mut gone = gone.iter();
        gone.try_for_each(|part| em.destroy("view", &self.part(part)))
    }

    /// Outside of an expansion, there are no slots, so the pages of tabs are only patched.
    fn draw_again(&self, em: &mut Em) -> io::Result<()> {
        if self.kind != "tabs" {
            return self.draw(em);
        }
        self.draw_tab_bar(em)?;
        for i in 0..self.options().len() {
            em.patch(
                "view",
                &self.part(&format!("page{i}")),
                &[self.page_class(i)],
            )?;
        }
        Ok(())
    }
}

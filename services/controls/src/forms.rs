//! Controls with one value: `switch`, `radio-group`, `segmented`, `tabs`, `stepper` and
//! `progress-bar`, the `share-bar`, and the `navigation-view`, which has none. See `CONTROLS.md`.

use std::collections::HashMap;
use std::io::{self, Write};

use byo::emitter::Emitter;
use byo::protocol::Prop;

use crate::expand::{control_height, control_text};
use crate::state::{Daemon, expansion_prefix, number};

const KINDS: [&str; 8] = [
    "switch",
    "radio-group",
    "segmented",
    "tabs",
    "stepper",
    "progress-bar",
    "share-bar",
    "navigation-view",
];

/// How long something has to be held until it repeats, and how fast that is
const HOLD: u64 = 400;
const REPEAT: u64 = 60;

/// How long a bar without a value takes to get to the other side
const SWEEP: u64 = 1100;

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
    /// The focus is only shown to those who use the keyboard.
    uses_keys: bool,
    /// Where the light of a bar without a value is
    is_at_end: bool,
}

#[derive(Default)]
pub struct Forms {
    forms: HashMap<String, Form>,
    /// By the start of the IDs of their parts
    prefixes: HashMap<String, String>,
}

type Out<'a> = &'a mut dyn Write;
type Em = Emitter<Vec<u8>>;

fn class(class: impl Into<String>) -> Prop {
    Prop::val("class", class.into())
}

fn text(em: &mut Em, id: &str, content: &str, look: &str) -> io::Result<()> {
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

/// As few digits as there can be
fn show(value: f64) -> String {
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
        match self.has_focus && self.uses_keys {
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
            props.extend([Prop::val("events", events), Prop::flag("focusable")]);
        }
        props
    }

    fn draw(&self, em: &mut Em) -> io::Result<()> {
        match self.kind.as_str() {
            "switch" => self.draw_switch(em),
            "radio-group" => self.draw_radios(em),
            "segmented" => self.draw_segments(em, "root", self.get("class")),
            "tabs" => self.draw_tabs(em),
            "stepper" => self.draw_stepper(em),
            "progress-bar" => self.draw_progress(em),
            "share-bar" => self.draw_shares(em),
            _ => self.draw_navigation(em),
        }
    }

    fn faint(&self) -> &'static str {
        if self.is("disabled") {
            "skin-control-disabled"
        } else {
            ""
        }
    }

    fn draw_switch(&self, em: &mut Em) -> io::Result<()> {
        let is_hovered = self.is_hovered("root");
        let state = match (self.is_on(), is_hovered) {
            (true, false) => "skin-switch-on",
            (true, true) => "skin-switch-on skin-switch-on-hover",
            (false, false) => "",
            (false, true) => "skin-switch-hover",
        };
        let look = format!(
            "flex-row items-center gap-group rounded-full {} {}",
            self.faint(),
            self.get("class")
        );
        em.upsert_with("view", &self.part("root"), &self.active(look), |em| {
            let look = format!(
                "relative w-9 h-5 shrink-0 skin-switch {state} {}",
                self.ring()
            );
            em.upsert_with("view", &self.part("track"), &[class(look)], |em| {
                let place = if self.is_on() {
                    "translate-x-4"
                } else {
                    "translate-x-0"
                };
                let look =
                    format!("absolute left-[2px] top-[2px] w-4 h-4 {place} skin-switch-knob");
                em.upsert("view", &self.part("knob"), &[class(look)])
            })?;
            match self.get("label") {
                "" => Ok(()),
                label => text(em, &self.part("label"), label, "text-sm skin-control-label"),
            }
        })
    }

    fn draw_radios(&self, em: &mut Em) -> io::Result<()> {
        let direction = match self.is("inline") {
            true => "flex-row flex-wrap gap-x-4 gap-y-2",
            false => "flex-col gap-2",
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
                let props = [
                    class("flex-row items-center gap-group"),
                    Prop::val("events", "pointerenter, pointerleave"),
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
                let look = format!(
                    "flex-1 items-center justify-center px-3 {}",
                    skins(item, "")
                );
                let props = [
                    class(look),
                    Prop::val("events", "pointerenter, pointerleave"),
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

    fn draw_tabs(&self, em: &mut Em) -> io::Result<()> {
        let look = format!("flex flex-col {}", self.get("class"));
        let chosen = self.chosen();
        em.upsert_with("view", &self.part("root"), &[class(look)], |em| {
            let look = [class("w-full flex-row justify-center shrink-0 pb-3")];
            em.upsert_with("view", &self.part("top"), &look, |em| {
                self.draw_segments(em, "bar", "max-w-full")
            })?;
            for (i, (value, _)) in self.options().iter().enumerate() {
                // All of them exist, so that they are as they were when someone comes back.
                let look = match chosen == Some(i) {
                    true => "w-full flex-1 min-h-0 flex-col",
                    false => "hidden",
                };
                em.upsert_with(
                    "view",
                    &self.part(&format!("page{i}")),
                    &[class(look)],
                    |em| {
                        em.slot_push(value)?;
                        em.pop()
                    },
                )?;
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
            let button = |em: &mut Em, part: &str, steps: f64| {
                let is_possible = self.stepped(steps).is_some();
                let back = match (is_possible, self.is_hovered(part)) {
                    (true, true) => "skin-stepper-button-hover",
                    _ => "",
                };
                let sign = match is_possible {
                    true => "skin-stepper-sign",
                    false => "skin-stepper-sign skin-stepper-sign-disabled",
                };
                let props = [
                    class(format!(
                        "relative w-7 h-full shrink-0 items-center justify-center \
                         skin-stepper-button {back}"
                    )),
                    Prop::val(
                        "events",
                        "pointerdown, pointerup, lostpointercapture, pointerenter, pointerleave",
                    ),
                ];
                em.upsert_with("view", &self.part(part), &props, |em| {
                    let line = format!("w-[10px] h-[1.5px] {sign}");
                    em.upsert("view", &self.part(&format!("{part}line")), &[class(line)])?;
                    if steps < 0.0 {
                        return Ok(());
                    }
                    let line = format!("absolute w-[1.5px] h-[10px] {sign}");
                    em.upsert("view", &self.part(&format!("{part}line2")), &[class(line)])
                })
            };
            button(em, "less", -1.0)?;
            // There is a field next to it that shows the number.
            if self.is("plain") {
                return button(em, "more", 1.0);
            }
            let look = [class("flex-1 min-w-10 px-1 items-center justify-center")];
            em.upsert_with("view", &self.part("box"), &look, |em| {
                let value = format!("{}{}", show(self.amount()), self.get("unit"));
                let look = format!(
                    "{} text-fg whitespace-nowrap",
                    control_text(self.get("size"))
                );
                text(em, &self.part("value"), &value, &look)
            })?;
            button(em, "more", 1.0)
        })
    }

    /// How much of it is done, from 0 to 1. `None` if nobody knows.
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
                    "rounded-l-full"
                } else {
                    "rounded-l-[3px]"
                };
                let right = if is_last {
                    "rounded-r-full"
                } else {
                    "rounded-r-[3px]"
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
        em.upsert_with("view", &self.part("root"), &[class(look)], |em| {
            self.draw_header(em)?;
            let look = "w-full relative h-track overflow-clip skin-progress-track";
            em.upsert_with("view", &self.part("track"), &[class(look)], |em| {
                em.upsert("view", &self.part("fill"), &self.fill())
            })
        })
    }

    fn fill(&self) -> [Prop; 2] {
        let skins = match self.get("state") {
            "error" => "skin-progress-fill skin-progress-fill-error",
            "paused" => "skin-progress-fill skin-progress-fill-paused",
            _ => "skin-progress-fill",
        };
        match self.done() {
            Some(done) => [
                class(format!("h-full transition-all duration-300 {skins}")),
                Prop::val("width", format!("{:.1}%", done * 100.0)),
            ],
            None => {
                // It is 40 % wide, so the other end is 1.5 times that away.
                let place = match self.is_at_end {
                    true => "motion-safe:left-[60%]",
                    false => "motion-safe:left-[0%] motion-reduce:left-[30%]",
                };
                let moves = "absolute motion-safe:transition-all duration-1000 ease-in-out";
                [
                    class(format!("h-full {moves} {place} {skins}")),
                    Prop::val("width", "40%"),
                ]
            }
        }
    }

    /// Whether it moves by itself
    fn sweeps(&self) -> bool {
        self.kind == "progress-bar" && self.done().is_none() && self.get("state").is_empty()
    }

    fn draw_navigation(&self, em: &mut Em) -> io::Result<()> {
        let look = format!("@container relative flex flex-row {}", self.get("class"));
        let shows_content = self.get("showing") == "content";
        // From 672 px, there is space for both.
        let (side, content) = match shows_content {
            true => ("hidden", "flex-1"),
            false => ("w-full", "hidden @2xl:flex @2xl:flex-1"),
        };
        em.upsert_with("view", &self.part("root"), &[class(look)], |em| {
            let width = self.number("sidebar-width").unwrap_or(240.0);
            let look = format!(
                "{side} h-full @2xl:flex flex-col shrink-0 @2xl:w-[{width}px] \
                 @2xl:border-r border-line"
            );
            em.upsert_with("view", &self.part("side"), &[class(look)], |em| {
                em.slot_push("sidebar")?;
                em.pop()
            })?;
            let look = format!("{content} h-full min-w-0 flex-col");
            em.upsert_with("view", &self.part("content"), &[class(look)], |em| {
                let look = "w-full h-safe-top-or-11 px-safe-top-or-2 shrink-0 flex-row \
                            items-center gap-group @2xl:hidden";
                em.upsert_with("view", &self.part("bar"), &[class(look)], |em| {
                    let props = [
                        Prop::val("icon", "sf:arrow.left fd:go-previous"),
                        Prop::val("label", "Back"),
                        Prop::val("variant", "bubble"),
                    ];
                    em.upsert("button", &self.part("back"), &props)?;
                    let look = "text-sm font-semibold text-fg whitespace-nowrap";
                    text(em, &self.part("title"), self.get("title"), look)
                })?;
                let rest = [
                    class("w-full flex-1 min-h-0 flex-col"),
                    Prop::val("safe-area", "inherit"),
                ];
                em.upsert_with("view", &self.part("rest"), &rest, |em| {
                    em.slot_push("_")?;
                    em.pop()
                })
            })
        })
    }
}

fn frame(out: Out, write: impl FnOnce(&mut Em) -> io::Result<()>) -> io::Result<()> {
    let mut em = Emitter::new(Vec::new());
    write(&mut em)?;
    let commands = em.into_inner();
    if commands.is_empty() {
        return Ok(());
    }
    Emitter::new(out).frame(|em| em.raw(&commands))
}

fn arm(em: &mut Em, id: &str, delay: u64) -> io::Result<()> {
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
                uses_keys: true,
                is_at_end: false,
            }
        });
        if !form.props.is_empty() {
            swept = form.sweeps();
        }
        form.props = props;
        self.prefixes.insert(form.prefix.clone(), id.to_owned());
        frame(out, |em| {
            let mut inside = Emitter::new(Vec::new());
            form.draw(&mut inside)?;
            em.expanded_with(seq, |em| em.raw(&inside.into_inner()))?;
            let timer = form.part("sweep");
            match (swept, form.sweeps()) {
                (false, true) => arm(em, &timer, 50),
                (true, false) => em.destroy("timer", &timer),
                _ => Ok(()),
            }
        })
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
        if (kind, part.as_str()) == ("press", "back") {
            let seq = daemon.next_seq("back");
            return frame(out, |em| em.event("back", seq, id, seat.as_slice())).map(|()| true);
        }
        if form.is("disabled") {
            return Ok(false);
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
            }
            ("focus" | "blur", _) => form.has_focus = kind == "focus",
            ("pointerdown", _) if get("button").unwrap_or("0") != "0" => return Ok(false),
            ("pointerdown", part) => {
                form.uses_keys = false;
                match form.kind.as_str() {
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
                        // It is told about what is in it, where only the option has a meaning.
                        let target = get("target").unwrap_or_default();
                        let target = target.rsplit(':').next().unwrap_or(target);
                        let target = target.strip_prefix(&form.prefix).unwrap_or_default();
                        let index = target.trim_start_matches(|c: char| !c.is_ascii_digit());
                        let index = index.parse().ok();
                        let option = index.and_then(|i: usize| form.options().get(i).copied());
                        value = option.map(|(v, _)| v.to_owned());
                    }
                }
            }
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
                form.uses_keys = true;
                let key = get("key").unwrap_or_default();
                let step = match key {
                    "ArrowRight" | "ArrowDown" => 1,
                    "ArrowLeft" | "ArrowUp" => -1,
                    _ => 0,
                };
                match form.kind.as_str() {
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
        if form.sweeps() {
            frame(out, |em| em.destroy("timer", &form.part("sweep")))?;
        }
        Ok(true)
    }
}

impl Form {
    /// Outside of an expansion, there are no slots, so the pages of tabs are only patched.
    fn draw_again(&self, em: &mut Em) -> io::Result<()> {
        if self.kind != "tabs" {
            return self.draw(em);
        }
        self.draw_segments(em, "bar", "max-w-full")?;
        let chosen = self.chosen();
        for i in 0..self.options().len() {
            let look = match chosen == Some(i) {
                true => "w-full flex-1 min-h-0 flex-col",
                false => "hidden",
            };
            em.patch("view", &self.part(&format!("page{i}")), &[class(look)])?;
        }
        Ok(())
    }
}

//! A `dial`, for what has a knob on a device. One turns it by dragging up or down, as it is too small to follow its edge, or
//! by pressing the scale around it. It belongs to `small.rs`.

use std::f64::consts::TAU;
use std::io;

use byo::protocol::Prop;
use byo_kit::props::{get, has};

use super::{Em, Out, Small};
use crate::aria;
use crate::bars::Answer;
use crate::expand::format_value;
use crate::forms::{class, frame, show, text};
use crate::state::{Daemon, number};

/// How many degrees there are from one end to the other, with the gap at the bottom
const SWEEP: f64 = 270.0;
/// How far one has to drag it from one end to the other, and how much further with Shift
const WAY: f64 = 160.0;
const FINE: f64 = 8.0;
/// More lines than that are too close to each other.
const MOST_TICKS: usize = 41;

#[derive(Debug, Clone, Copy)]
pub struct Drag {
    x: f64,
    y: f64,
    /// Where it would be without steps
    raw: f64,
    /// It follows the pointer around the middle.
    is_around: bool,
}

impl Small {
    fn min(&self) -> f64 {
        self.number("min").unwrap_or(0.0)
    }

    fn max(&self) -> f64 {
        let max = self.number("max").unwrap_or(100.0);
        if max > self.min() {
            max
        } else {
            self.min() + 1.0
        }
    }

    fn step(&self) -> f64 {
        self.number("step").filter(|s| *s >= 0.0).unwrap_or(1.0)
    }

    fn range(&self) -> f64 {
        self.max() - self.min()
    }

    /// Where it is. While someone drags it, that counts.
    fn place(&self) -> f64 {
        let said = self.number("value").or(self.value);
        let usual = self.number("from").unwrap_or(self.min());
        let dragged = self.drag.map(|d| self.snapped(d.raw));
        let now = dragged.or(said).unwrap_or(usual);
        now.clamp(self.min(), self.max())
    }

    /// The closest step, with 0.3 instead of 0.30000000000000004
    fn snapped(&self, raw: f64) -> f64 {
        let (min, max, step) = (self.min(), self.max(), self.step());
        let value = match step > 0.0 {
            true => min + ((raw.clamp(min, max) - min) / step).round() * step,
            false => raw.clamp(min, max),
        };
        let rounded = (value * 1e9).round() / 1e9;
        if value.abs() < 1e6 { rounded } else { value }.clamp(min, max)
    }

    /// Beyond an end, it stays there, or begins again if there are none.
    fn limited(&self, raw: f64) -> f64 {
        match self.is("endless") {
            true => self.min() + (raw - self.min()).rem_euclid(self.range()),
            false => raw.clamp(self.min(), self.max()),
        }
    }

    /// Degrees from the start to the end
    fn sweep(&self) -> f64 {
        if self.is("endless") { 360.0 } else { SWEEP }
    }

    /// Which way the mark points for a value, clockwise from the top
    fn angle(&self, value: f64) -> f64 {
        let part = (value - self.min()) / self.range();
        let start = if self.is("endless") {
            0.0
        } else {
            -SWEEP / 2.0
        };
        start + part * self.sweep()
    }

    /// The value in the direction of a point, from the middle
    fn value_towards(&self, x: f64, y: f64) -> f64 {
        let angle = x.atan2(-y) / TAU * 360.0;
        let start = if self.is("endless") {
            0.0
        } else {
            -SWEEP / 2.0
        };
        let part = (angle - start).rem_euclid(360.0) / self.sweep();
        // In the gap, the closer end counts.
        let gap = (360.0 - self.sweep()) / self.sweep();
        let part = match part > 1.0 + gap / 2.0 {
            true => 0.0,
            false => part.min(1.0),
        };
        self.min() + part * self.range()
    }

    fn size(&self) -> f64 {
        match self.get("size") {
            "sm" => 32.0,
            "lg" => 64.0,
            "xl" => 88.0,
            _ => 44.0,
        }
    }

    fn ticks(&self) -> usize {
        let usual = match self.looks.has_ticks || self.looks.has_no_arcs {
            // Those of the steps, if one can tell them apart
            true => match self.range() / self.step() {
                steps if steps <= 20.0 => steps.round() as usize + 1,
                _ => 11,
            },
            false => 0,
        };
        let wanted = self.number("ticks").map_or(usual, |t| t.max(0.0) as usize);
        wanted.min(MOST_TICKS)
    }

    /// How far the knob is from the edge, which is where the scale around it is
    fn around(&self) -> f64 {
        let part = if self.ticks() > 0 { 0.17 } else { 0.09 };
        (self.size() * part).round().max(3.0)
    }

    /// What it says below it. An app can have words of its own for that, such as `−∞`.
    fn amount(&self) -> String {
        match self.props.get("text") {
            Some(text) => text.clone(),
            None => {
                let amount = format_value(self.place(), self.step());
                format!("{amount}{}", self.get("unit"))
            }
        }
    }

    pub(super) fn dial_props(&self) -> Vec<Prop> {
        let mut props = Vec::new();
        for (name, amount) in [
            ("min", Some(self.min())),
            ("max", Some(self.max())),
            ("value", Some(self.place())),
            ("step", Some(self.step())),
            ("from", self.number("from")),
            ("mark", self.number("mark")),
        ] {
            props.extend(amount.map(|a| Prop::val(name, show(a))));
        }
        let ticks = self.number("ticks").map(|_| self.ticks());
        props.extend(ticks.map(|t| Prop::val("ticks", t.to_string())));
        props.extend(self.is("endless").then(|| Prop::flag("endless")));
        props.extend((!self.is("plain")).then(|| Prop::val("text", self.amount())));
        props
    }

    /// The part of the arc that is filled, from the value that it begins at
    fn arc(&self) -> Prop {
        // Percents of the whole circle
        let full = self.sweep() / 3.6;
        let part = |value: f64| (value - self.min()) / self.range() * full;
        let start = self.number("from").unwrap_or(self.min());
        let start = part(start.clamp(self.min(), self.max()));
        let now = part(self.place());
        let (a, b) = (start.min(now), start.max(now));
        let filled = match self.is("disabled") {
            true => "fg-faint",
            false => "accent",
        };
        let from = if self.is("endless") { 0.0 } else { 225.0 };
        let gap = match self.is("endless") {
            true => String::new(),
            false => format!(", transparent {full:.2}% 100%"),
        };
        let arc = format!(
            "conic-gradient(from {from}deg at 50% 50%, line-strong 0% {a:.2}%, {filled} {a:.2}% {b:.2}%, line-strong {b:.2}% {full:.2}%{gap})"
        );
        Prop::val("background-gradient", arc)
    }

    /// One of the lines around it
    fn tick(&self, index: usize, count: usize) -> [Prop; 2] {
        let last = match self.is("endless") {
            true => count,
            false => count - 1,
        };
        let value = self.min() + self.range() * index as f64 / last.max(1) as f64;
        let start = self.number("from").unwrap_or(self.min());
        let (a, b) = (start.min(self.place()), start.max(self.place()));
        // Half a step of rounding doesn't matter.
        let tiny = self.range() / 1000.0;
        let is_on = value >= a - tiny && value <= b + tiny && !self.is("disabled");
        let on = if is_on { "skin-dial-tick-on" } else { "" };
        let around = self.around();
        let look = format!(
            "absolute left-1/2 top-0 w-[2px] h-[{}px] -ml-px skin-dial-tick {on}",
            (around - 3.0).max(2.0)
        );
        [class(look), Prop::val("rotate", show(self.angle(value)))]
    }

    pub(super) fn draw_dial(&self, em: &mut Em) -> io::Result<()> {
        let faint = match self.is("disabled") {
            true => "skin-control-disabled",
            false => "",
        };
        let look = format!(
            "flex flex-col items-center gap-1 shrink-0 {faint} {}",
            self.get("class")
        );
        let mut root = vec![class(look), aria::role("slider")];
        root.extend(aria::range(
            self.place(),
            Some(self.min()),
            Some(self.max()),
        ));
        root.push(Prop::val("aria-valuetext", self.amount()));
        root.extend(self.name().map(|n| Prop::val("aria-label", n.to_owned())));
        root.extend(self.active("keydown,focus,blur", true));
        let size = self.size();
        em.upsert_with("view", &self.part("root"), &root, |em| {
            let small = |name: &str, content: &str, look: &str, em: &mut Em| match content {
                "" => Ok(()),
                _ => text(em, &self.part(name), content, look),
            };
            let look = "text-xs whitespace-nowrap skin-control-label";
            small("label", self.get("label"), look, em)?;
            let ring = match self.has_ring() {
                true => "skin-focus-ring",
                false => "",
            };
            // What is clockwise is so in all languages.
            let mut area = vec![class(format!(
                "relative w-[{size}px] h-[{size}px] shrink-0 rounded-full rounded-always dir-ltr {ring}"
            ))];
            if !self.is("disabled") {
                let events = "pointerdown,pointermove,pointerup,lostpointercapture,pointerenter,pointerleave,dblclick";
                area.push(Prop::val("events", events));
            }
            em.upsert_with("view", &self.part("area"), &area, |em| self.draw_knob(em))?;
            let amount = match self.is("plain") {
                true => String::new(),
                false => self.amount(),
            };
            let look = "text-xs whitespace-nowrap skin-dial-value";
            small("value", &amount, look, em)
        })
    }

    fn draw_knob(&self, em: &mut Em) -> io::Result<()> {
        let (size, around, count) = (self.size(), self.around(), self.ticks());
        let inside = "absolute inset-0 pointer-events-none";
        let scale = [class(inside)];
        em.upsert_with("view", &self.part("scale"), &scale, |em| {
            if count == 0 {
                let look = format!("{inside} rounded-full rounded-always");
                em.upsert("view", &self.part("arc"), &[class(look), self.arc()])
            } else {
                for i in 0..count {
                    let [look, angle] = self.tick(i, count);
                    let turned = [class(inside), angle];
                    let id = self.part(&format!("turned{i}"));
                    em.upsert_with("view", &id, &turned, |em| {
                        em.upsert("view", &self.part(&format!("tick{i}")), &[look])
                    })?;
                }
                Ok(())
            }
        })?;
        let state = match (self.drag.is_some(), self.is_hovered) {
            (true, _) => "skin-dial-knob-pressed",
            (_, true) => "skin-dial-knob-hover",
            _ => "",
        };
        // It lies on the scale, if that is an arc.
        let look =
            format!("absolute inset-[{around}px] pointer-events-none skin-dial-knob {state}");
        em.upsert("view", &self.part("knob"), &[class(look)])?;
        let turned = [
            class(format!("absolute inset-[{around}px] pointer-events-none")),
            Prop::val("rotate", show(self.angle(self.place()))),
        ];
        em.upsert_with("view", &self.part("hand"), &turned, |em| {
            let width = if size >= 64.0 { 3.0 } else { 2.0 };
            let length = (size * 0.2).round();
            let look = format!(
                "absolute left-1/2 top-[3px] w-[{width}px] h-[{length}px] -ml-[{}px] skin-dial-mark",
                width / 2.0
            );
            em.upsert("view", &self.part("mark"), &[class(look)])
        })
    }

    pub(super) fn on_dial(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        kind: &str,
        id: &str,
        props: &[Prop],
    ) -> io::Result<Answer> {
        let at = |name: &str| get(props, name).and_then(number).unwrap_or(0.0);
        let before = self.place();
        let (mut captures, mut is_done) = (false, false);
        // What it is told to be now. Each of those with a pointer is only for as long as it is down.
        match kind {
            "pointerenter" => self.is_hovered = true,
            "pointerleave" => self.is_hovered = false,
            "pointerdown" => {
                if get(props, "button").unwrap_or("0") != "0" {
                    return Ok(false.into());
                }
                let middle = self.size() / 2.0;
                let (x, y) = (at("x"), at("y"));
                let far = (x - middle).hypot(y - middle);
                let is_around = self.is("endless") || far > middle - self.around();
                let raw = match is_around && far > 2.0 {
                    true => self.value_towards(x - middle, y - middle),
                    false => before,
                };
                self.drag = Some(Drag {
                    x,
                    y,
                    raw,
                    is_around,
                });
                captures = true;
            }
            "pointermove" => {
                let Some(mut drag) = self.drag else {
                    return Ok(false.into());
                };
                let (x, y) = (at("x"), at("y"));
                let middle = self.size() / 2.0;
                if drag.is_around {
                    let new = self.value_towards(x - middle, y - middle);
                    // It doesn't jump from one end to the other through the gap.
                    let jumps = (new - drag.raw).abs() > self.range() / 2.0;
                    if !jumps || self.is("endless") {
                        drag.raw = new;
                    }
                } else {
                    let way = WAY * if has(props, "mod-shift") { FINE } else { 1.0 };
                    let moved = (x - drag.x) + (drag.y - y);
                    drag.raw = self.limited(drag.raw + moved / way * self.range());
                }
                (drag.x, drag.y) = (x, y);
                self.drag = Some(drag);
            }
            "pointerup" | "lostpointercapture" => {
                if self.drag.is_none() {
                    return Ok(true.into());
                }
                is_done = true;
            }
            "dblclick" => {
                let usual = self.number("mark").or(self.number("default-value"));
                let Some(usual) = usual.or(self.number("from")) else {
                    return Ok(false.into());
                };
                return self.go_to(out, daemon, id, usual, props);
            }
            // A widget of the platform is turned.
            "input" | "change" => {
                let Some(value) = get(props, "value").and_then(number) else {
                    return Ok(false.into());
                };
                if kind == "change" && self.drag.is_none() {
                    return self.go_to(out, daemon, id, value, props);
                }
                self.drag = Some(Drag {
                    x: 0.0,
                    y: 0.0,
                    raw: value,
                    is_around: false,
                });
                is_done = kind == "change";
            }
            "keydown" => {
                let Some(new) = self.after_key(props) else {
                    return Ok(false.into());
                };
                return self.go_to(out, daemon, id, new, props);
            }
            _ => return Ok(false.into()),
        }
        let now = self.place();
        if is_done {
            self.drag = None;
        }
        if self.number("value").is_none() && (now != before || is_done) {
            self.value = Some(now);
        }
        let told = said(now, props);
        frame(out, |em| {
            self.draw(em)?;
            if now != before {
                em.event("input", daemon.next_seq("input"), id, &told)?;
            }
            match is_done {
                true => em.event("change", daemon.next_seq("change"), id, &told),
                false => Ok(()),
            }
        })?;
        Ok(Answer {
            handled: true,
            captures,
            action: None,
        })
    }

    fn after_key(&self, props: &[Prop]) -> Option<f64> {
        let mods = ["mod-ctrl", "mod-alt", "mod-meta"];
        if mods.iter().any(|m| has(props, m)) {
            return None;
        }
        let step = match self.step() {
            step if step > 0.0 => step,
            _ => self.range() / 100.0,
        };
        let steps = match get(props, "key")? {
            "ArrowUp" | "ArrowRight" => 1.0,
            "ArrowDown" | "ArrowLeft" => -1.0,
            "PageUp" => 10.0,
            "PageDown" => -10.0,
            "Home" => return Some(self.min()),
            "End" => return Some(self.max()),
            _ => return None,
        };
        Some(self.limited(self.place() + steps * step))
    }

    /// It is somewhere else at once, without being dragged.
    fn go_to(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        id: &str,
        value: f64,
        props: &[Prop],
    ) -> io::Result<Answer> {
        let new = self.snapped(value);
        if new == self.place() {
            return Ok(true.into());
        }
        if self.number("value").is_none() {
            self.value = Some(new);
        }
        let told = said(new, props);
        frame(out, |em| {
            self.draw(em)?;
            em.event("input", daemon.next_seq("input"), id, &told)?;
            em.event("change", daemon.next_seq("change"), id, &told)
        })?;
        Ok(true.into())
    }
}

fn said(value: f64, event: &[Prop]) -> Vec<Prop> {
    let seat = get(event, "seat").map(|s| Prop::val("seat", s.to_owned()));
    std::iter::once(Prop::val("value", show(value)))
        .chain(seat)
        .collect()
}

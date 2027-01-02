//! Small things with a look of their own: `dial`, `spinner`, `status-light`, `help-button` and `hyperlink`. See `CONTROLS.md`.

use std::collections::HashMap;
use std::io;

use byo::protocol::Prop;
use byo_kit::native::Native;
use byo_kit::props::{get, has};
use byo_kit::tr;

use crate::aria;
use crate::bars::Answer;
use crate::expand::control_text;
use crate::forms::{Em, Out, arm, class, frame, show, text};
use crate::keys;
use crate::native::{common, input};
use crate::state::{Daemon, expansion_prefix, number};

#[path = "dial.rs"]
mod dial;

const KINDS: [&str; 5] = [
    "dial",
    "spinner",
    "status-light",
    "help-button",
    "hyperlink",
];

/// A spinner is told to turn so often in so many seconds, so that it goes on without anyone being woken up for it.
const TURNS: u32 = 60;
/// How often that is done until the angle begins at 0 again, as large numbers aren't exact any more
const ROUNDS: u32 = 40;
/// How long it takes to get fainter, if nothing should move
const FADE: u64 = 1000;

/// What a theme or person wants all of them to look like
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Looks {
    /// Dials have lines around them instead of an arc.
    pub has_ticks: bool,
    /// Another platform draws them, and can't draw arcs, as these are gradients around a point.
    pub has_no_arcs: bool,
    /// Nothing should move.
    pub is_calm: bool,
    /// Lights also differ by their shape.
    pub has_shapes: bool,
}

#[derive(Default)]
struct Small {
    kind: String,
    prefix: String,
    props: HashMap<String, String>,
    looks: Looks,
    is_hovered: bool,
    is_pressed: bool,
    has_focus: bool,
    /// It was reached with a controller, and the compositor shows that around it.
    is_directed: bool,
    /// Of a dial, unless the app says it itself
    value: Option<f64>,
    drag: Option<dial::Drag>,
    /// How often a spinner has been told to go on
    rounds: u32,
    /// Which widget of the platform it is, if it is one
    native: Option<&'static str>,
}

#[derive(Default)]
pub struct Smalls {
    all: HashMap<String, Small>,
    /// By the start of the IDs of their parts
    prefixes: HashMap<String, String>,
    looks: Looks,
    native: Native,
}

impl Small {
    fn get(&self, name: &str) -> &str {
        self.props.get(name).map_or("", String::as_str)
    }

    fn is(&self, name: &str) -> bool {
        self.props.get(name).is_some_and(|v| v != "false")
    }

    fn number(&self, name: &str) -> Option<f64> {
        self.props.get(name).and_then(|v| number(v))
    }

    fn part(&self, name: &str) -> String {
        format!("{}-{name}", self.prefix)
    }

    /// What it is called for those who can't see it
    fn name(&self) -> Option<&str> {
        let names = ["aria-label", "label"].map(|name| self.get(name));
        names.into_iter().find(|n| !n.is_empty())
    }

    fn has_ring(&self) -> bool {
        self.has_focus && !self.is_directed && !self.is("disabled")
    }

    /// The events and so on of something that can be pressed
    fn active(&self, events: &'static str, own_arrows: bool) -> Vec<Prop> {
        if self.is("disabled") {
            let blur = self.has_focus.then(|| Prop::val("events", "focus,blur"));
            return blur.into_iter().chain(aria::disabled(true)).collect();
        }
        let mut props = vec![Prop::val("events", events)];
        props.extend(keys::focusable(own_arrows));
        props
    }

    fn widget(&self, native: &Native) -> Option<&'static str> {
        let name = KINDS.into_iter().find(|k| *k == self.kind)?;
        if native.has(name) {
            return Some(name);
        }
        // An ordinary button with a question mark is what most platforms would have there.
        (name == "help-button" && native.has("button")).then_some("button")
    }

    fn native_props(&self, widget: &'static str) -> Vec<Prop> {
        let mut props = common(widget, &self.props);
        match self.kind.as_str() {
            "dial" => props.extend(self.dial_props()),
            "help-button" => {
                props.retain(|p| !matches!(p.key(), "label" | "aria-label"));
                props.push(Prop::val("aria-label", self.help_name().to_owned()));
                props.extend((widget == "button").then(|| Prop::val("label", "?")));
            }
            "hyperlink" => {
                for name in ["url", "variant"] {
                    let value = self.get(name);
                    props.extend((!value.is_empty()).then(|| Prop::val(name, value.to_owned())));
                }
                props.extend(self.is("visited").then(|| Prop::flag("visited")));
            }
            "spinner" => {
                props.extend(self.is("paused").then(|| Prop::flag("paused")));
                let is_unnamed = self.name().is_none();
                let name = || Prop::val("aria-label", tr!("In progress"));
                props.extend(is_unnamed.then(name));
            }
            "status-light" => {
                props.push(Prop::val("state", self.state()));
                props.retain(|p| p.key() != "aria-label");
                props.push(Prop::val("aria-label", self.light_name()));
                props.extend(self.looks.has_shapes.then(|| Prop::flag("shapes")));
            }
            _ => {}
        }
        if matches!(self.kind.as_str(), "dial" | "help-button" | "hyperlink") {
            let own_arrows = self.kind == "dial";
            props.extend(input(self.is("disabled"), self.has_focus, own_arrows, ""));
            props.extend(self.is_pressed.then(|| Prop::flag("pressed")));
        }
        props
    }

    fn draw(&self, em: &mut Em) -> io::Result<()> {
        if let Some(widget) = self.native {
            return em.upsert("native", &self.part("root"), &self.native_props(widget));
        }
        match self.kind.as_str() {
            "dial" => self.draw_dial(em),
            "spinner" => self.draw_spinner(em),
            "status-light" => self.draw_light(em),
            "help-button" => self.draw_help(em),
            _ => self.draw_link(em),
        }
    }

    /// What is next to a spinner or light
    fn draw_label(&self, em: &mut Em) -> io::Result<()> {
        match self.get("label") {
            "" => Ok(()),
            label => {
                let size = control_text(self.get("size"));
                let look = format!("{size} skin-control-label");
                text(em, &self.part("label"), label, &look)
            }
        }
    }

    /// Take away what isn't there with the looks that it has now.
    fn clear(&self, em: &mut Em) -> io::Result<()> {
        match self.kind.as_str() {
            _ if self.native.is_some() => Ok(()),
            "dial" => em.destroy("view", &self.part("scale")),
            "status-light" if self.looks.has_shapes => em.destroy("view", &self.part("light")),
            "status-light" => em.destroy("view", &self.part("sign")),
            _ => Ok(()),
        }
    }

    // -- Spinners --------------------------------------------------------------------

    /// Whether it has to be told to go on
    fn turns(&self) -> bool {
        self.kind == "spinner" && self.native.is_none() && !self.is("paused")
    }

    fn wheel(&self) -> [Prop; 2] {
        let size = match self.get("size") {
            "sm" => "w-3 h-3",
            "lg" => "w-7 h-7",
            "xl" => "w-10 h-10",
            _ => "w-4 h-4",
        };
        let is_faint = self.looks.is_calm && self.rounds % 2 == 1;
        let (moves, angle) = match (self.looks.is_calm, self.rounds) {
            (true, _) if is_faint => ("transition-opacity duration-1000 opacity-40", 0),
            (true, _) => ("transition-opacity duration-1000", 0),
            // It goes back to the start at once.
            (false, 0) => ("", 0),
            (false, n) => (
                "transition-transform ease-linear duration-[60000ms]",
                n * TURNS * 360,
            ),
        };
        let look = format!("relative {size} shrink-0 pointer-events-none {moves}");
        [class(look), Prop::val("rotate", angle.to_string())]
    }

    fn draw_spinner(&self, em: &mut Em) -> io::Result<()> {
        let look = format!("flex-row items-center gap-group {}", self.get("class"));
        let name = self.name().unwrap_or(tr!("In progress")).to_owned();
        let root = [
            class(look),
            aria::role("progressbar"),
            Prop::val("aria-label", name),
        ];
        em.upsert_with("view", &self.part("root"), &root, |em| {
            em.upsert_with("view", &self.part("wheel"), &self.wheel(), |em| {
                for i in 0..8 {
                    // The brightest one is in front.
                    let seen = if i == 0 { 1.0 } else { f64::from(i) / 8.0 };
                    let spoke = [
                        class("absolute inset-0 flex flex-col items-center"),
                        Prop::val("rotate", (i * 45).to_string()),
                        Prop::val("opacity", show(0.15 + 0.85 * seen)),
                    ];
                    em.upsert_with("view", &self.part(&format!("spoke{i}")), &spoke, |em| {
                        let look = [class("w-[12%] h-[30%] shrink-0 skin-spinner-spoke")];
                        em.upsert("view", &self.part(&format!("line{i}")), &look)
                    })?;
                }
                Ok(())
            })?;
            self.draw_label(em)
        })
    }

    /// Go on, or begin.
    fn turn(&self, em: &mut Em, has_turned: bool) -> io::Result<()> {
        let timer = self.part("turn");
        match (self.turns(), self.rounds) {
            (true, 0) => arm(em, &timer, 50),
            (true, _) if self.looks.is_calm => arm(em, &timer, FADE),
            (true, _) => arm(em, &timer, u64::from(TURNS) * 1000),
            (false, _) if has_turned => em.destroy("timer", &timer),
            (false, _) => Ok(()),
        }
    }

    // -- Lights ----------------------------------------------------------------------

    fn state(&self) -> &'static str {
        match self.get("state") {
            "good" | "ok" | "success" => "good",
            "warning" => "warning",
            "bad" | "error" | "danger" => "bad",
            "info" => "info",
            _ => "off",
        }
    }

    /// What it says, also to those who can't see the color
    fn light_name(&self) -> String {
        let state = match self.state() {
            // Translators: What a green light stands for
            "good" => tr!("OK"),
            "warning" => tr!("Warning"),
            // Translators: What a red light stands for
            "bad" => tr!("Error"),
            "info" => tr!("Information"),
            // Translators: What a gray light stands for, such as that of a server that isn’t used
            _ => tr!("Inactive"),
        };
        match self.name() {
            Some(name) if self.get("aria-label").is_empty() => format!("{name}, {state}"),
            Some(name) => name.to_owned(),
            None => state.to_owned(),
        }
    }

    fn draw_light(&self, em: &mut Em) -> io::Result<()> {
        let look = format!("flex-row items-center gap-group {}", self.get("class"));
        let root = [
            class(look),
            aria::role("img"),
            Prop::val("aria-label", self.light_name()),
        ];
        let (size, sign) = match self.get("size") {
            "sm" => ("w-2 h-2", "w-3 h-3 text-[9px]"),
            "lg" => ("w-3.5 h-3.5", "w-5 h-5 text-[14px]"),
            "xl" => ("w-5 h-5", "w-7 h-7 text-[20px]"),
            _ => ("w-2.5 h-2.5", "w-4 h-4 text-[11px]"),
        };
        let state = self.state();
        em.upsert_with("view", &self.part("root"), &root, |em| {
            if self.looks.has_shapes {
                self.draw_sign(em, state, sign)?;
            } else {
                // On a screen without colors, the shape always says it.
                let shape = match state {
                    "warning" => {
                        "gray:rounded-none gray:rotate-45 mono:rounded-none mono:rotate-45"
                    }
                    "bad" => "gray:rounded-none mono:rounded-none",
                    _ => "",
                };
                let look =
                    format!("{size} shrink-0 skin-status-light skin-status-light-{state} {shape}");
                em.upsert("view", &self.part("light"), &[class(look)])?;
            }
            self.draw_label(em)
        })
    }

    /// A light with a shape of its own. It isn't an icon, as those of a theme may look alike or have no colors.
    fn draw_sign(&self, em: &mut Em, state: &str, size: &str) -> io::Result<()> {
        let (shape, sign) = match state {
            "good" => ("inset-0", "✓"),
            // So that it isn't larger than the others when it is turned
            "warning" => ("inset-[10%] rounded-none rotate-45", "!"),
            "bad" => ("inset-[5%] rounded-none", "×"),
            "info" => ("inset-0", "i"),
            _ => ("inset-[10%]", "–"),
        };
        let ink = match state {
            "off" => "text-fg-muted",
            "warning" => "text-black",
            _ => "text-white",
        };
        let root = format!("relative flex items-center justify-center shrink-0 {size}");
        em.upsert_with("view", &self.part("sign"), &[class(root)], |em| {
            let look = format!("absolute skin-status-light skin-status-light-{state} {shape}");
            em.upsert("view", &self.part("plate"), &[class(look)])?;
            text(
                em,
                &self.part("letter"),
                sign,
                &format!("leading-none font-bold {ink}"),
            )
        })
    }

    // -- Help, and links ---------------------------------------------------------------

    fn help_name(&self) -> &str {
        self.name().unwrap_or(tr!("Help"))
    }

    fn draw_help(&self, em: &mut Em) -> io::Result<()> {
        let size = match self.get("size") {
            "sm" => "w-control-sm h-control-sm",
            "lg" => "w-control-lg h-control-lg",
            "xl" => "w-control-xl h-control-xl",
            _ => "w-control h-control",
        };
        let state = match (self.is("disabled"), self.is_pressed, self.is_hovered) {
            (true, ..) => "skin-help-button-disabled",
            (_, true, _) => "skin-help-button-pressed",
            (_, _, true) => "skin-help-button-hover",
            _ => "",
        };
        let ring = match self.has_ring() {
            true => "skin-button-focus",
            false => "",
        };
        let look = format!(
            "flex items-center justify-center shrink-0 {size} skin-help-button {state} {ring} {}",
            self.get("class")
        );
        let mut root = vec![
            class(look),
            aria::role("button"),
            Prop::val("aria-label", self.help_name().to_owned()),
        ];
        root.extend(self.active(keys::EVENTS, false));
        em.upsert_with("view", &self.part("root"), &root, |em| {
            let faint = match self.is("disabled") {
                true => "skin-help-button-label-disabled",
                false => "",
            };
            let size = control_text(self.get("size"));
            let look = format!("{size} pointer-events-none skin-help-button-label {faint}");
            text(em, &self.part("sign"), "?", &look)
        })
    }

    fn draw_link(&self, em: &mut Em) -> io::Result<()> {
        // What explains a word looks different from what leads somewhere else, as on old help pages.
        let kind = match self.get("variant") {
            "term" => "link-term",
            _ => "link",
        };
        let mut skins = format!("skin-{kind}");
        for (name, is_so) in [
            ("visited", self.is("visited") && !self.is("disabled")),
            ("hover", self.is_hovered),
            ("pressed", self.is_pressed),
            ("disabled", self.is("disabled")),
        ] {
            if is_so {
                skins += &format!(" skin-{kind}-{name}");
            }
        }
        let ring = match self.has_ring() {
            true => "skin-focus-ring",
            false => "",
        };
        let look = format!(
            "inline-flex flex-row items-center gap-1 min-w-0 rounded-[3px] {ring} {}",
            self.get("class")
        );
        let mut root = vec![class(look), aria::role("link")];
        root.extend(self.name().map(|n| Prop::val("aria-label", n.to_owned())));
        if !self.is("disabled") {
            root.push(Prop::val("cursor", "pointer"));
        }
        root.extend(self.active(keys::EVENTS, false));
        em.upsert_with("view", &self.part("root"), &root, |em| {
            let size = control_text(self.get("size"));
            if !self.get("icon").is_empty() {
                let size = if size == "text-base" { 18 } else { 15 };
                let props = [
                    Prop::val("name", self.get("icon").to_owned()),
                    Prop::val("size", size.to_string()),
                    class(format!("shrink-0 pointer-events-none {skins} no-underline")),
                ];
                em.upsert("icon", &self.part("icon"), &props)?;
            }
            let label = match self.get("label") {
                "" => self.get("url"),
                label => label,
            };
            let look = format!("min-w-0 truncate {size} pointer-events-none {skins}");
            text(em, &self.part("label"), label, &look)
        })
    }
}

impl Smalls {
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
        if self.all.get(id).is_some_and(|s| s.kind != kind) {
            self.all.remove(id);
        }
        let small = self.all.entry(id.to_owned()).or_insert_with(|| Small {
            kind,
            prefix: expansion_prefix(id),
            value: props.get("default-value").and_then(|v| number(v)),
            ..Small::default()
        });
        let has_turned = !small.props.is_empty() && small.turns();
        small.props = props;
        small.looks = self.looks;
        if small.is("disabled") {
            // Nobody says when the pointer leaves it, or lets go.
            (small.is_hovered, small.is_pressed, small.drag) = (false, false, None);
        }
        small.native = small.widget(&self.native);
        self.prefixes.insert(small.prefix.clone(), id.to_owned());
        frame(out, |em| {
            let mut inside = Em::new(Vec::new());
            small.draw(&mut inside)?;
            em.expanded_with(seq, |em| em.raw(&inside.into_inner()))?;
            // One that turns already goes on.
            if has_turned != small.turns() {
                small.turn(em, has_turned)?;
            }
            Ok(())
        })
    }

    /// Draw those again that `change` says something for: whether only some of its parts are others.
    fn redraw(&mut self, out: Out, change: impl Fn(&mut Small) -> Option<bool>) -> io::Result<()> {
        frame(out, |em| {
            for small in self.all.values_mut() {
                let has_turned = small.turns();
                let Some(is_part) = change(small) else {
                    continue;
                };
                small.rounds = 0;
                if is_part {
                    small.clear(em)?;
                }
                small.draw(em)?;
                small.turn(em, has_turned)?;
            }
            Ok(())
        })
    }

    pub fn looks(&self) -> Looks {
        self.looks
    }

    /// The theme, or what someone needs to see better, is another one now.
    pub fn set_looks(&mut self, out: Out, looks: Looks) -> io::Result<()> {
        let old = std::mem::replace(&mut self.looks, looks);
        if old == looks {
            return Ok(());
        }
        self.redraw(out, |small| {
            small.looks = looks;
            let is_new = match small.kind.as_str() {
                "dial" => (old.has_ticks, old.has_no_arcs) != (looks.has_ticks, looks.has_no_arcs),
                "spinner" => old.is_calm != looks.is_calm,
                "status-light" => old.has_shapes != looks.has_shapes,
                _ => false,
            };
            is_new.then(|| small.native.is_none())
        })
    }

    /// There are other widgets now, or people want another look.
    pub fn set_native(&mut self, out: Out, native: &Native) -> io::Result<()> {
        let looks = Looks {
            has_no_arcs: native.is_there(),
            ..self.looks
        };
        self.set_looks(out, looks)?;
        self.native = native.clone();
        self.redraw(out, |small| {
            let widget = small.widget(native);
            // Nobody says when the pointer leaves what isn't there any more.
            let is_new = small.native != widget;
            if is_new {
                (small.is_hovered, small.is_pressed, small.drag) = (false, false, None);
                small.native = widget;
            }
            is_new.then_some(false)
        })
    }

    /// Which one a part belongs to, and the name of the part
    pub fn owner_of(&self, part: &str) -> Option<(String, String)> {
        let part = part.rsplit(':').next().unwrap_or(part);
        let at = part.rfind('-')?;
        let id = self.prefixes.get(&part[..at])?;
        Some((id.clone(), part[at + 1..].to_owned()))
    }

    pub fn on_event(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        kind: &str,
        (id, part): &(String, String),
        props: &[Prop],
    ) -> io::Result<Answer> {
        let Some(small) = self.all.get_mut(id) else {
            return Ok(false.into());
        };
        if (kind, part.as_str()) == ("fire", "turn") {
            if !small.turns() {
                return Ok(true.into());
            }
            small.rounds = match small.rounds {
                n if n >= ROUNDS => 0,
                n => n + 1,
            };
            return frame(out, |em| {
                em.patch("view", &small.part("wheel"), &small.wheel())?;
                small.turn(em, true)
            })
            .map(|()| true.into());
        }
        if matches!(kind, "focus" | "blur") {
            small.has_focus = kind == "focus";
            small.is_directed = has(props, "directional");
            small.is_pressed = false;
            return frame(out, |em| small.draw(em)).map(|()| true.into());
        }
        if small.is("disabled") {
            return Ok(false.into());
        }
        if small.kind == "dial" {
            return small.on_dial(out, daemon, kind, id, props);
        }
        if !matches!(small.kind.as_str(), "hyperlink" | "help-button") {
            return Ok(false.into());
        }
        let is_space = get(props, "key") == Some(" ")
            && !["mod-ctrl", "mod-alt", "mod-meta"]
                .iter()
                .any(|m| has(props, m));
        let mut is_press = false;
        match kind {
            "pointerenter" => small.is_hovered = true,
            "pointerleave" => (small.is_hovered, small.is_pressed) = (false, false),
            "pointerdown" if get(props, "button").unwrap_or("0") == "0" => small.is_pressed = true,
            "pointerup" => small.is_pressed = false,
            "click" | "press" => is_press = true,
            // As with buttons, it is done once the key is released.
            "keydown" if is_space => small.is_pressed |= !has(props, "repeat"),
            "keydown" if get(props, "key") == Some("Escape") && small.is_pressed => {
                small.is_pressed = false;
            }
            "keyup" if is_space && small.is_pressed => {
                small.is_pressed = false;
                is_press = true;
            }
            _ => return Ok(false.into()),
        }
        let mut told = byo_kit::opening::asked_by(props);
        let url = small.get("url");
        told.extend((!url.is_empty()).then(|| Prop::val("url", url.to_owned())));
        frame(out, |em| {
            small.draw(em)?;
            match is_press {
                true => em.event("press", daemon.next_seq("press"), id, &told),
                false => Ok(()),
            }
        })?;
        Ok(true.into())
    }

    /// Returns whether it was one of ours.
    pub fn destroy(&mut self, out: Out, id: &str) -> io::Result<bool> {
        let Some(small) = self.all.remove(id) else {
            return Ok(false);
        };
        self.prefixes.remove(&small.prefix);
        if small.turns() {
            frame(out, |em| em.destroy("timer", &small.part("turn")))?;
        }
        Ok(true)
    }
}

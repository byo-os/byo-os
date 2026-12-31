//! Controls that are widgets of the platform instead of our own drawings: what is in their `native` objects, and what comes
//! back from them. That goes the same ways as what is done to the drawn ones. See `platforms/WIDGETS.md`.

use std::collections::HashMap;
use std::io;

use byo::emitter::Emitter;
use byo::protocol::{EventKind, Prop};
use byo_kit::native::Native;
use byo_kit::props::get;

use crate::expand::{format_value, sign_of, slider_ticks, spoken};
use crate::signs::Sign;
use crate::state::{ControlKind, ControlState, KindState, number};
use crate::{StdinHandler, ack_only, draw_control, keys, toolbar};

/// Classes that say where something is and how large, and nothing about what it looks like
const LAYOUT: &[&str] = &[
    "hidden",
    "absolute",
    "relative",
    "fixed",
    "sticky",
    "static",
    "grow",
    "shrink",
    "flex-1",
    "flex-auto",
    "flex-none",
    "flex-initial",
];
const LAYOUT_STARTS: &[&str] = &[
    "w-",
    "h-",
    "size-",
    "min-w-",
    "min-h-",
    "max-w-",
    "max-h-",
    "m-",
    "mx-",
    "my-",
    "mt-",
    "mr-",
    "mb-",
    "ml-",
    "ms-",
    "me-",
    "flex-[",
    "basis-",
    "grow-",
    "shrink-",
    "self-",
    "justify-self-",
    "place-self-",
    "order-",
    "col-",
    "row-",
    "top-",
    "right-",
    "bottom-",
    "left-",
    "start-",
    "end-",
    "inset-",
    "z-",
    "aspect-",
];
/// These only matter in something like `hidden md:flex`, where they say that it is there again.
const SHOWN: [&str; 3] = ["flex", "inline-flex", "block"];

/// A class of an alert, whose buttons have a ring although the keys go to its body
const RING: &str = "skin-button-focus";

/// Leave out all classes that aren't about layout, as the platform decides about the rest.
fn layout(classes: &str) -> String {
    let is_layout = |full: &&str| {
        let full = *full;
        let class = full.rsplit(':').next().unwrap_or(full);
        let class = class.trim_start_matches(['!', '-']);
        LAYOUT.contains(&class)
            || LAYOUT_STARTS.iter().any(|start| class.starts_with(start))
            || full.contains(':') && SHOWN.contains(&class)
    };
    let kept: Vec<&str> = classes.split_whitespace().filter(is_layout).collect();
    kept.join(" ")
}

fn text(props: &HashMap<String, String>, name: &str) -> Option<String> {
    props.get(name).filter(|v| !v.is_empty()).cloned()
}

fn is_set(props: &HashMap<String, String>, name: &str) -> bool {
    props.get(name).is_some_and(|v| v != "false")
}

/// Leave out the label where one doesn't see it. It still says what this is.
fn hide_label(all: &mut Vec<Prop>) {
    let Some(at) = all.iter().position(|p| p.key() == "label") else {
        return;
    };
    let label = all.remove(at);
    if let (Prop::Value { value, .. }, false) = (label, all.iter().any(|p| p.key() == "aria-label"))
    {
        all.push(Prop::val("aria-label", value));
    }
}

/// What all widgets have, from the props of a control
pub fn common(widget: &'static str, props: &HashMap<String, String>) -> Vec<Prop> {
    let mut all = vec![Prop::val("widget", widget)];
    let class = layout(props.get("class").map_or("", String::as_str));
    all.extend((!class.is_empty()).then(|| Prop::val("class", class)));
    for name in ["label", "aria-label", "tooltip"] {
        all.extend(text(props, name).map(|value| Prop::val(name, value)));
    }
    if matches!(widget, "radio-group" | "segmented" | "select" | "stepper") {
        hide_label(&mut all);
    }
    let size = text(props, "size").filter(|s| matches!(s.as_str(), "sm" | "lg" | "xl"));
    all.extend(size.map(|size| Prop::val("size", size)));
    all.extend(is_set(props, "disabled").then(|| Prop::flag("disabled")));
    all
}

/// The same for keys and the focus, which are as those of a drawn control. `more` are other events, with a comma before
/// each.
pub fn input(is_disabled: bool, has_focus: bool, own_arrows: bool, more: &str) -> Vec<Prop> {
    if is_disabled {
        let blur = has_focus.then(|| Prop::val("events", "focus,blur"));
        return blur.into_iter().collect();
    }
    let events = format!("{}{more}", keys::KEY_EVENTS);
    let mut props = vec![Prop::val("events", events)];
    props.extend(keys::focusable(own_arrows));
    props
}

/// `options` with a value and a label in each line
pub fn options<'a>(options: impl Iterator<Item = &'a str>, separator: Option<&str>) -> Prop {
    let line = |line: &str| match line.contains('=') || Some(line) == separator {
        true => line.to_owned(),
        false => format!("{line}={line}"),
    };
    let lines: Vec<String> = options.map(line).collect();
    Prop::val("options", lines.join("\n"))
}

/// Whether a control is a widget now. What is in a toolbar or group depends on what is next to it, so we draw that.
pub fn is_widget(native: &Native, state: &ControlState) -> bool {
    let is_row = state.props.get("variant").is_some_and(|v| v == "row");
    match state.kind() {
        ControlKind::Button if is_row || toolbar::is_ours(state) => false,
        ControlKind::Button => native.has("button"),
        ControlKind::Checkbox => native.has("checkbox"),
        ControlKind::Slider => native.has("slider"),
        ControlKind::ButtonGroup | ControlKind::Scrollbar | ControlKind::ScrollView => false,
    }
}

/// Make or change the object of a control that is a widget.
pub fn draw<W: io::Write>(em: &mut Emitter<W>, state: &ControlState) -> io::Result<()> {
    let mut props = match state.kind() {
        ControlKind::Checkbox => checkbox(state),
        ControlKind::Slider => slider(state),
        _ => button(state),
    };
    let hovers = [
        (EventKind::PointerEnter, ",pointerenter"),
        (EventKind::PointerLeave, ",pointerleave"),
    ];
    let wanted = hovers
        .iter()
        .filter(|(kind, _)| state.app_wants_event(kind));
    let more: String = wanted.map(|(_, name)| *name).collect();
    let own_arrows = state.kind() == ControlKind::Slider;
    props.extend(input(state.disabled, state.has_focus, own_arrows, &more));
    em.upsert("native", &format!("{}-root", state.id_prefix), &props)
}

fn button(state: &ControlState) -> Vec<Prop> {
    let mut all = common("button", &state.props);
    if let Some(sign) = sign_of(state) {
        all.retain(|p| !matches!(p.key(), "label" | "aria-label"));
        let icon = match sign {
            Sign::Plus => "sf:plus fd:list-add",
            _ => "sf:xmark fd:window-close",
        };
        all.push(Prop::val("icon", icon));
        let name = spoken(state);
        all.extend((!name.is_empty()).then(|| Prop::val("aria-label", name.to_owned())));
    } else {
        all.extend(text(&state.props, "icon").map(|icon| Prop::val("icon", icon)));
    }
    let variant = match state.props.get("variant").map(String::as_str) {
        Some("primary") => Some("primary"),
        Some("danger") => Some("danger"),
        Some("ghost") => Some("plain"),
        _ => None,
    };
    all.extend(variant.map(|variant| Prop::val("variant", variant)));
    let classes = state.props.get("class").map_or("", String::as_str);
    for (name, is_so) in [
        ("default", is_set(&state.props, "default")),
        (
            "pressed",
            state.pressed() || is_set(&state.props, "pressed"),
        ),
        ("focused", classes.split_whitespace().any(|c| c == RING)),
        ("opens-menu", toolbar::opens_menu(state)),
    ] {
        all.extend(is_so.then(|| Prop::flag(name)));
    }
    all
}

fn checkbox(state: &ControlState) -> Vec<Prop> {
    let mut all = common("checkbox", &state.props);
    if state.is_mixed() {
        all.push(Prop::flag("mixed"));
    } else if state.checked() == Some(true) {
        all.push(Prop::flag("checked"));
    }
    all
}

fn slider(state: &ControlState) -> Vec<Prop> {
    let mut all = common("slider", &state.props);
    let (min, max) = (state.slider_min(), state.slider_max());
    let value = state.value().unwrap_or(50.0).clamp(min, max);
    let step = state.slider_step();
    if state.props.contains_key("plain") {
        hide_label(&mut all);
    } else {
        all.push(Prop::val("text", format_value(value, step)));
    }
    for (name, amount) in [
        ("min", Some(min)),
        ("max", Some(max)),
        ("value", Some(value)),
        ("step", Some(step.max(0.0))),
        ("mark", state.slider_mark()),
        ("from", state.props.get("from").and_then(|v| number(v))),
    ] {
        all.extend(amount.map(|amount| Prop::val(name, amount.to_string())));
    }
    // If the app doesn't say it, our themes decide whether there are any.
    let ticks = match state.props.contains_key("ticks") {
        true => slider_ticks(state),
        false => 0,
    };
    all.extend((ticks > 0).then(|| Prop::val("ticks", ticks.to_string())));
    all
}

impl StdinHandler {
    /// There are other widgets now, or people want another look. Draw what isn't as it should be any more.
    pub fn redraw_native(&mut self) -> io::Result<()> {
        self.forms.set_native(&mut self.stdout, &self.native)?;
        self.selects.set_native(&mut self.stdout, &self.native)?;
        self.alerts.set_native(&self.native);
        let mut changed = Vec::new();
        for state in self.daemon.controls.values_mut() {
            let is_native = is_widget(&self.native, state);
            if state.is_native != is_native {
                state.is_native = is_native;
                // Nobody says when the pointer leaves what isn't there any more.
                state.release();
                changed.push(&*state);
            }
        }
        if changed.is_empty() {
            return Ok(());
        }
        Emitter::new(&mut self.stdout)
            .frame(|em| changed.iter().try_for_each(|state| draw_control(em, state)))
    }

    /// Someone has done something with the widget of a button, checkbox or slider.
    pub fn on_widget(
        &mut self,
        kind: &EventKind,
        seq: u64,
        id: &str,
        props: &[Prop],
    ) -> io::Result<()> {
        let name = kind.as_str();
        let Some(state) = self.daemon.get(id).filter(|s| !s.disabled) else {
            return ack_only(&mut self.stdout, name, seq);
        };
        match (state.kind(), kind) {
            (ControlKind::Slider, _) => self.on_slider_widget(kind, seq, id, props),
            (ControlKind::Checkbox, EventKind::Change) => {
                let new = get(props, "checked").map(|v| v != "false");
                match new.is_some() && new == state.checked() && !state.is_mixed() {
                    true => ack_only(&mut self.stdout, name, seq),
                    false => self.press(name, seq, id, props),
                }
            }
            (_, EventKind::Press) => self.press(name, seq, id, props),
            _ => ack_only(&mut self.stdout, name, seq),
        }
    }

    /// It is dragged as long as it says `!input`, and released with `!change`.
    fn on_slider_widget(
        &mut self,
        kind: &EventKind,
        seq: u64,
        id: &str,
        props: &[Prop],
    ) -> io::Result<()> {
        let name = kind.as_str();
        let (Some(raw), Some(state)) = (
            get(props, "value").and_then(number),
            self.daemon.get_mut(id),
        ) else {
            return ack_only(&mut self.stdout, name, seq);
        };
        let new = state.slider_value_at(raw);
        let is_controlled = state.is_controlled_slider();
        let KindState::Slider {
            pressed,
            value,
            drag_value,
            ..
        } = &mut state.kind_state
        else {
            return ack_only(&mut self.stdout, name, seq);
        };
        match kind {
            EventKind::Input => {
                if !std::mem::replace(pressed, true) {
                    *drag_value = None;
                }
                self.drag_slider(name, seq, id, raw, false)
            }
            EventKind::Change if *pressed => {
                *drag_value = Some(new);
                if !is_controlled {
                    *value = Some(new);
                }
                self.on_pointer_up(name, seq, id)
            }
            EventKind::Change => {
                ack_only(&mut self.stdout, name, seq)?;
                self.slide_to(id, new)
            }
            _ => ack_only(&mut self.stdout, name, seq),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_layout_is_passed_on() {
        assert_eq!(layout(""), "");
        assert_eq!(
            layout("w-full px-4 -mt-2 text-lg md:w-40 bg-accent hover:bg-raised self-end"),
            "w-full -mt-2 md:w-40 self-end"
        );
        assert_eq!(
            layout("flex-1 flex-col min-w-[72px] rounded-lg"),
            "flex-1 min-w-[72px]"
        );
        assert_eq!(layout("hidden md:flex flex"), "hidden md:flex");
        assert_eq!(layout("skin-button-focus shrink-0 opacity-50"), "shrink-0");
    }

    #[test]
    fn options_have_a_value_and_a_label() {
        let lines = || ["a=A = 1", "b", "-"].into_iter();
        assert_eq!(
            options(lines(), Some("-")),
            Prop::val("options", "a=A = 1\nb=b\n-")
        );
        assert_eq!(
            options(lines(), None),
            Prop::val("options", "a=A = 1\nb=b\n-=-")
        );
    }
}

//! Controls that are widgets of the platform instead of our own drawings: what is in their `native` objects, and what comes
//! back from them. That goes the same ways as what is done to the drawn ones. See `platforms/WIDGETS.md`.

use std::collections::HashMap;
use std::io;

use byo::emitter::Emitter;
use byo::protocol::{EventKind, Prop};
use byo_kit::native::Native;
use byo_kit::props::get;

use crate::expand::{format_value, scrollbar_place, sign_of, slider_ticks, spoken};
use crate::scrolling::emit_scroll_to;
use crate::signs::Sign;
use crate::state::{ControlKind, ControlState, KindState, number};
use crate::{StdinHandler, ack_only, draw_control, keys, native_bars, toolbar};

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

/// Widgets with something in them that others have made
const CONTAINERS: [&str; 9] = [
    "toolbar",
    "toolbar-title",
    "button-group",
    "bubble",
    "source-list",
    "source-item",
    "list-item",
    "navigation-view",
    "tab-bar",
];

/// The types that these are made for
const TYPES: [&str; 10] = [
    "toolbar",
    "toolbar-item",
    "toolbar-space",
    "toolbar-separator",
    "button",
    "button-group",
    "source-list",
    "source-item",
    "list-item",
    "navigation-view",
];

/// Our picture is in the widget already, so it only has to leave space for one.
pub const DRAWN: &str = "drawn-icon";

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
    if matches!(
        widget,
        "radio-group" | "segmented" | "tabs" | "select" | "stepper"
    ) {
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
        ControlKind::Button if is_row => false,
        ControlKind::ButtonGroup => native_bars::is_widget(native, state),
        ControlKind::Button if toolbar::is_ours(state) => native_bars::is_widget(native, state),
        ControlKind::Button => native.has("button"),
        ControlKind::Checkbox => native.has("checkbox"),
        ControlKind::Slider => native.has("slider"),
        // Those on top of the content are ours.
        ControlKind::Scrollbar => native.has("scroll-bar") && state.scrollbar_style() == "classic",
        ControlKind::ScrollView => false,
    }
}

/// Make or change the object of a control that is a widget.
pub fn draw<W: io::Write>(em: &mut Emitter<W>, state: &ControlState) -> io::Result<()> {
    let mut props = match state.kind() {
        ControlKind::ButtonGroup => return native_bars::patch_group(em, state),
        // It never has the focus.
        ControlKind::Scrollbar => {
            return em.upsert(
                "native",
                &format!("{}-root", state.id_prefix),
                &scroll_bar(state),
            );
        }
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
    let mut more: String = wanted.map(|(_, name)| *name).collect();
    // Toolbars have to know whether there is space for it.
    let is_in_bar = state.kind() == ControlKind::Button && toolbar::spot(state).is_in_bar;
    more += if is_in_bar { ",resize" } else { "" };
    let own_arrows = state.kind() == ControlKind::Slider;
    props.extend(input(state.disabled, state.has_focus, own_arrows, &more));
    if state.disabled && is_in_bar {
        let blur = if state.has_focus { "focus,blur," } else { "" };
        props.retain(|p| p.key() != "events");
        props.push(Prop::val("events", format!("{blur}resize")));
    }
    let size = state
        .drawn_icon
        .filter(|_| state.kind() == ControlKind::Button);
    let size = size.filter(|_| props.iter().any(|p| p.key() == "icon"));
    let id = format!("{}-root", state.id_prefix);
    let Some(size) = size else {
        return em.upsert("native", &id, &props);
    };
    props.push(Prop::flag(DRAWN));
    em.upsert_with("native", &id, &props, |em| draw_picture(em, state, size))
}

/// Our own picture in a button, where that of the platform would be
fn draw_picture<W: io::Write>(
    em: &mut Emitter<W>,
    state: &ControlState,
    size: f64,
) -> io::Result<()> {
    let icon = match sign_of(state) {
        Some(sign) => icon_of(sign).to_owned(),
        None => text(&state.props, "icon").unwrap_or_default(),
    };
    let is_toned = |name: &str| state.props.get(name).is_some_and(|v| v == "danger");
    let color = match state.props.get("variant").map(String::as_str) {
        Some("primary" | "danger") => "text-on-accent",
        _ if is_toned("tone") => "text-on-accent",
        _ if state.props.get("tone").is_some_and(|t| t == "accent") => "text-on-accent",
        _ => "text-fg",
    };
    let place = match toolbar::spot(state).has_caption {
        true => "items-start pt-1",
        false => "items-center",
    };
    let faint = if state.disabled { "opacity-50" } else { "" };
    let look =
        format!("absolute inset-0 flex {place} justify-center pointer-events-none {color} {faint}");
    let part = |name: &str| format!("{}-{name}", state.id_prefix);
    em.upsert_with("view", &part("pic"), &[Prop::val("class", look)], |em| {
        let props = [Prop::val("name", icon), Prop::val("size", size.to_string())];
        em.upsert("icon", &part("pic-icon"), &props)
    })
}

/// What a widget of the platform can say about an icon that it has no picture for, with the `size` that it would have
pub fn size_of_missing(props: &[Prop]) -> f64 {
    let size = get(props, "size").and_then(number).unwrap_or(16.0);
    size.clamp(8.0, 64.0)
}

fn icon_of(sign: Sign) -> &'static str {
    match sign {
        Sign::Plus => "sf:plus fd:list-add",
        _ => "sf:xmark fd:window-close",
    }
}

fn button(state: &ControlState) -> Vec<Prop> {
    let mut all = common("button", &state.props);
    if let Some(sign) = sign_of(state) {
        all.retain(|p| !matches!(p.key(), "label" | "aria-label"));
        all.push(Prop::val("icon", icon_of(sign)));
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
    if toolbar::is_ours(state) || toolbar::spot(state).is_in_bar {
        let spot = toolbar::spot(state);
        all.extend(native_bars::button(state));
        // Toolbars decide about sizes themselves.
        if spot.is_in_bar || spot.is_in_group {
            all.retain(|p| !matches!(p.key(), "class" | "size"));
            all.push(Prop::val("class", format!("shrink-0 {}", spot.hidden)));
        } else if text(&state.props, "icon").is_some() {
            // As in one that we draw: the icon says it, and the pointer what it means.
            let label =
                text(&state.props, "label").filter(|_| !state.props.contains_key("tooltip"));
            all.extend(label.map(|label| Prop::val("tooltip", label)));
            hide_label(&mut all);
        }
    }
    for (name, is_so) in [
        ("default", is_set(&state.props, "default")),
        (
            "pressed",
            state.pressed() || is_set(&state.props, "pressed"),
        ),
        ("focused", classes.split_whitespace().any(|c| c == RING)),
        ("opens-menu", toolbar::opens_menu(state)),
        ("toggles", state.props.contains_key("toggles")),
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

fn scroll_bar(state: &ControlState) -> Vec<Prop> {
    let KindState::Scrollbar {
        content_size,
        viewport_size,
        ..
    } = &state.kind_state
    else {
        return Vec::new();
    };
    let most = (content_size - viewport_size).max(0.0);
    let now = state.props.get("scroll-position").and_then(|v| number(v));
    let way = match state.is_vertical() {
        true => "vertical",
        false => "horizontal",
    };
    vec![
        Prop::val("widget", "scroll-bar"),
        Prop::val("class", scrollbar_place(state)),
        Prop::val("direction", way),
        Prop::val("value", now.unwrap_or(0.0).clamp(0.0, most).to_string()),
        Prop::val("max", most.to_string()),
        Prop::val("page", viewport_size.to_string()),
    ]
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
        self.smalls.set_native(&mut self.stdout, &self.native)?;
        self.selects.set_native(&mut self.stdout, &self.native)?;
        self.alerts.set_native(&self.native);
        let are_asked = self.redraw_containers()?;
        let mut changed = Vec::new();
        for state in self.daemon.controls.values_mut() {
            let is_native = is_widget(&self.native, state);
            if state.is_native != is_native {
                state.is_native = is_native;
                // Nobody says when the pointer leaves what isn't there any more.
                state.release();
                let is_asked = are_asked
                    && matches!(state.kind(), ControlKind::Button | ControlKind::ButtonGroup);
                changed.extend((!is_asked).then_some(&*state));
            }
        }
        if changed.is_empty() {
            return Ok(());
        }
        Emitter::new(&mut self.stdout)
            .frame(|em| changed.iter().try_for_each(|state| draw_control(em, state)))
    }

    /// What others have put into something would be gone with it, so it isn't enough to draw these again. We are asked for
    /// them once more, as if we had just started. Returns whether we are.
    fn redraw_containers(&mut self) -> io::Result<bool> {
        let now: Vec<&str> = CONTAINERS
            .into_iter()
            .filter(|name| self.native.has(name))
            .collect();
        if now == self.containers {
            return Ok(false);
        }
        self.containers = now;
        self.bars.set_native(&self.native);
        self.sources.set_native(&self.native);
        self.sidebars.set_native(&self.native);
        let has_none = self.lists.set_native(&self.native);
        if has_none && self.bars.is_empty() && self.sources.is_empty() && self.sidebars.is_empty() {
            return Ok(false);
        }
        self.ask_for_containers()?;
        Ok(true)
    }

    pub fn ask_for_containers(&mut self) -> io::Result<()> {
        Emitter::new(&mut self.stdout).frame(|em| {
            em.unclaim_many(&TYPES)?;
            em.claim_many(&TYPES)
        })
    }

    /// Someone has done something with the widget of a button, checkbox, slider or scroll bar.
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
            (ControlKind::Scrollbar, _) => self.on_scroll_bar_widget(kind, seq, id, props),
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

    /// Scroll to where its thumb is now. While that is dragged, it says `!input`.
    fn on_scroll_bar_widget(
        &mut self,
        kind: &EventKind,
        seq: u64,
        id: &str,
        props: &[Prop],
    ) -> io::Result<()> {
        let name = kind.as_str();
        let (Some(wanted), Some(state)) = (
            get(props, "value").and_then(number),
            self.daemon.get_mut(id),
        ) else {
            return ack_only(&mut self.stdout, name, seq);
        };
        let is_vertical = state.is_vertical();
        let KindState::Scrollbar {
            content_size,
            viewport_size,
            thumb_pressed,
            ..
        } = &mut state.kind_state
        else {
            return ack_only(&mut self.stdout, name, seq);
        };
        *thumb_pressed = *kind == EventKind::Input;
        let position = wanted.clamp(0.0, (*content_size - *viewport_size).max(0.0));
        let scroller = self.scroll_to(id, position);
        let Some(state) = self.daemon.get(id) else {
            return Ok(());
        };
        Emitter::new(&mut self.stdout).frame(|em| {
            em.ack(name, seq, &[Prop::val("handled", "true")])?;
            draw(em, state)?;
            emit_scroll_to(em, &scroller, is_vertical, position)
        })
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

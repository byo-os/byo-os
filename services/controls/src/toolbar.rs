//! Buttons that are bubbles, and groups of them that share one. See `BUTTONS.md`.

use std::collections::HashMap;
use std::io::{self, Write};

use byo::emitter::Emitter;
use byo::protocol::Prop;

use crate::bars::Place;
use crate::state::{ControlKind, ControlState};

/// What a button in a group knows about that. An app can't use names like these.
const GROUP_SIZE: &str = "group:size";
const GROUP_LINES: &str = "group:separators";

/// Where something is in a toolbar
const ORDER: &str = "bar:order";
const HIDDEN: &str = "bar:hidden";
const IN_BAR: &str = "bar:in";
const HELD: &str = "bar:held";

/// It is on top of a picture or so, and has to stand out from anything.
pub const SOLID: &str = "solid";

/// It is only to look at.
const SAMPLE: &str = "bar:sample";

fn is_set(props: &HashMap<String, String>, name: &str) -> bool {
    props.get(name).is_some_and(|v| v != "false")
}

/// Only what can be pressed is a bubble. Otherwise there is just its outline.
fn look(is_disabled: bool) -> &'static str {
    match is_disabled {
        false => "bubble mirror-160 film-60",
        true => "border border-line/60",
    }
}

/// What is behind one with the prop `solid`
pub fn solid(is_disabled: bool) -> &'static str {
    match is_disabled {
        false => "bg-raised/90 shadow-md",
        true => "bg-raised/70",
    }
}

/// Tell a button about the group that it is in.
pub fn put_into(props: &mut HashMap<String, String>, group: &ControlState) {
    let size = group.props.get("size").cloned().unwrap_or_default();
    props.insert(GROUP_SIZE.to_owned(), size);
    if is_set(&group.props, "separators") {
        props.insert(GROUP_LINES.to_owned(), String::new());
    }
}

/// Tell something about its place in a toolbar.
pub fn put_at(props: &mut HashMap<String, String>, place: Place) {
    props.insert(IN_BAR.to_owned(), String::new());
    props.remove(ORDER);
    props.remove(HIDDEN);
    props.remove(HELD);
    if place.is_held {
        props.insert(HELD.to_owned(), String::new());
    }
    if let Some(order) = place.order {
        props.insert(ORDER.to_owned(), order.to_string());
    }
    if place.is_hidden {
        props.insert(HIDDEN.to_owned(), String::new());
    }
}

/// Its place has changed.
pub fn patch_place<W: Write>(
    em: &mut Emitter<W>,
    state: &ControlState,
    place: Place,
) -> io::Result<()> {
    let class = match state.kind() {
        ControlKind::ButtonGroup => group_class(state),
        _ => root_class(state),
    };
    let mut props = place.props();
    props.push(Prop::val("class", class));
    em.patch("view", &part(state, "root"), &props)
}

/// Those of the root of something that may be in a toolbar
fn place_props(props: &HashMap<String, String>) -> Option<Prop> {
    let order = props.get(ORDER)?;
    Some(Prop::val("order", order.clone()))
}

/// Whether a button looks as they do here
pub fn is_ours(button: &ControlState) -> bool {
    let props = &button.props;
    props.contains_key(GROUP_SIZE)
        || props.contains_key(IN_BAR)
        || props.get("variant").is_some_and(|v| v == "bubble")
}

pub fn expand_group<W: Write>(em: &mut Emitter<W>, group: &ControlState) -> io::Result<()> {
    em.upsert_with("view", &part(group, "root"), &group_props(group), |em| {
        em.slot_push("_")?;
        em.pop()
    })
}

pub fn patch_group<W: Write>(em: &mut Emitter<W>, group: &ControlState) -> io::Result<()> {
    em.patch("view", &part(group, "root"), &group_props(group))
}

fn group_class(group: &ControlState) -> String {
    let class = group.props.get("class").map_or("", String::as_str);
    // The line of the first button is cut off, as it is to the left of it.
    let look = look(group.disabled);
    // What is selected has to stand out from it.
    let back = match (group.disabled, is_set(&group.props, "separators")) {
        _ if is_set(&group.props, SOLID) => solid(group.disabled),
        (true, _) => "",
        (_, true) => "bg-control/50",
        _ => "bg-hover",
    };
    let shown = hidden(group);
    format!("flex-row h-8 shrink-0 rounded-full overflow-clip {back} {look} {class} {shown}")
}

/// While something is dragged, there is only the space for it.
fn hidden(state: &ControlState) -> &'static str {
    let is = |name| state.props.contains_key(name);
    match (is(HIDDEN), is(HELD)) {
        (true, _) => "hidden",
        (_, true) => "opacity-0",
        _ => "",
    }
}

/// How buttons look in a toolbar, without being any. `group` has the props of one that they are in.
pub fn draw_sample<W: Write>(
    em: &mut Emitter<W>,
    id: &str,
    group: Option<&HashMap<String, String>>,
    buttons: &[HashMap<String, String>],
) -> io::Result<()> {
    let sample = |kind, id: &str, props: &HashMap<String, String>| {
        let mut props = props.clone();
        // It can be used, wherever it is now.
        for name in ["disabled", ORDER, HIDDEN, HELD] {
            props.remove(name);
        }
        props.insert("variant".to_owned(), "bubble".to_owned());
        props.insert(SAMPLE.to_owned(), String::new());
        ControlState::new(kind, id, &props)
    };
    let draw = |em: &mut Emitter<W>, group: Option<&ControlState>| {
        for (n, props) in buttons.iter().enumerate() {
            let mut button = sample(ControlKind::Button, &format!("{id}-b{n}"), props);
            button.props.remove(IN_BAR);
            if let Some(group) = group {
                put_into(&mut button.props, group);
            }
            expand_button(em, &button)?;
        }
        Ok(())
    };
    let Some(group) = group else {
        return draw(em, None);
    };
    let mut group = sample(ControlKind::ButtonGroup, id, group);
    group.props.remove(IN_BAR);
    em.upsert_with("view", &part(&group, "root"), &group_props(&group), |em| {
        draw(em, Some(&group))
    })
}

fn group_props(group: &ControlState) -> Vec<Prop> {
    let mut props = vec![Prop::val("class", group_class(group))];
    if group.props.contains_key(IN_BAR) {
        props.push(Prop::val("events", "resize"));
    }
    props.extend(place_props(&group.props));
    props
}

fn part(state: &ControlState, name: &str) -> String {
    format!("{}-{name}", state.id_prefix)
}

/// The color of one that stands out, unless it can't be used
fn tone(button: &ControlState) -> Option<&str> {
    let is_alone = !button.props.contains_key(GROUP_SIZE);
    let tone = button.props.get("tone").map(String::as_str);
    tone.filter(|_| is_alone && !button.disabled)
}

pub fn root_class(button: &ControlState) -> String {
    let props = &button.props;
    let is_alone = !props.contains_key(GROUP_SIZE);
    let width = match (props.contains_key("icon"), is_alone) {
        (true, true) => "w-8",
        (true, false) if props[GROUP_SIZE] == "sm" => "w-9",
        (true, false) => "w-10",
        _ => "px-3",
    };
    let look = if is_alone { look(button.disabled) } else { "" };
    let back = match (is_alone && !button.disabled, tone(button)) {
        (true, Some("accent")) => "bg-accent mirror-60 film-20",
        (true, Some("danger")) => "bg-danger mirror-60 film-20",
        // Deeper than the others
        _ if is_alone && is_set(props, SOLID) => solid(button.disabled),
        (true, Some("quiet")) => "bg-black/15 dark:bg-black/45 mirror-50 film-20",
        (true, _) => "bg-control/50",
        (false, _) => "",
    };
    let (height, width) = match (props.get("size").map(String::as_str), is_alone) {
        (Some("sm"), true) => ("h-7", if width == "w-8" { "w-7" } else { "px-2.5" }),
        (Some("lg"), true) => ("h-10", if width == "w-8" { "w-10" } else { "px-4" }),
        (Some("xl"), true) => ("h-12", if width == "w-8" { "w-12" } else { "px-5" }),
        _ => ("h-8", width),
    };
    // What the app says about its place and size counts more. Toolbars decide that themselves.
    let class = match is_alone && !props.contains_key(IN_BAR) {
        true => props.get("class").map_or("", String::as_str),
        false => "",
    };
    format!(
        "relative flex-row {height} shrink-0 items-center justify-center rounded-full {width} {look} {back} {class} {}",
        hidden(button)
    )
}

/// What is behind the icon
fn back_class(button: &ControlState) -> String {
    let is_alone = !button.props.contains_key(GROUP_SIZE);
    let place = if is_alone { "inset-0" } else { "inset-1" };
    let is_pressed = button.pressed() || is_set(&button.props, "pressed");
    let color = match (is_pressed, button.hover()) {
        _ if button.disabled => "bg-control-hover/0 bubble-0",
        _ if is_set(&button.props, "selected") => {
            "bg-accent/25 multicolor:bg-control-hover/60 multicolor:light:bg-raised/80 bubble film-60"
        }
        (true, _) if tone(button).is_some() => "bg-black/25 bubble-0",
        (_, true) if tone(button).is_some() => "bg-white/15 bubble-0",
        (true, _) => "bg-control-hover/80 bubble-0",
        (_, true) => "bg-control-hover/40 bubble-0",
        _ => "bg-control-hover/0 bubble-0",
    };
    format!("absolute {place} rounded-full transition-all duration-150 pointer-events-none {color}")
}

pub fn expand_button<W: Write>(em: &mut Emitter<W>, button: &ControlState) -> io::Result<()> {
    let props = &button.props;
    let class = |class: String| Prop::val("class", class);
    let mut root = vec![class(root_class(button))];
    let resizes = if props.contains_key(IN_BAR) {
        ",resize"
    } else {
        ""
    };
    root.extend(place_props(props));
    if button.disabled && !resizes.is_empty() {
        root.push(Prop::val("events", "resize"));
    }
    if !button.disabled && !props.contains_key(SAMPLE) {
        root.extend([
            Prop::val(
                "events",
                format!("pointerdown,pointerup,pointerenter,pointerleave,click{resizes}"),
            ),
            Prop::val("pointer-events", "auto"),
        ]);
    }
    em.upsert_with("view", &part(button, "root"), &root, |em| {
        if props.contains_key(GROUP_LINES) {
            let line = "absolute left-[-1px] top-2 w-px h-4 bg-line pointer-events-none";
            em.upsert("view", &part(button, "line"), &[class(line.to_owned())])?;
        }
        em.upsert("view", &part(button, "back"), &[class(back_class(button))])?;
        let faint = if button.disabled { "opacity-35" } else { "" };
        if let Some(icon) = props.get("icon") {
            let is_small = props.get(GROUP_SIZE).is_some_and(|s| s == "sm");
            let icon = [
                Prop::val("name", icon.clone()),
                Prop::val("size", if is_small { "20" } else { "24" }),
                class(format!("relative pointer-events-none {faint}")),
                Prop::flag("accent"),
            ];
            return em.upsert("icon", &part(button, "icon"), &icon);
        }
        let label = props.get("label").cloned().unwrap_or_default();
        let size = match props.get("size").map(String::as_str) {
            Some("sm") => "text-xs",
            Some("lg") => "text-base",
            Some("xl") => "text-xl",
            _ => "text-sm",
        };
        let color = match tone(button) {
            Some("accent") => "text-on-accent",
            Some("danger") => "text-on-danger",
            _ if button.disabled => "text-fg/35",
            _ => "text-fg",
        };
        let look =
            format!("relative {size} font-medium {color} whitespace-nowrap pointer-events-none");
        let label = [Prop::val("content", label), class(look)];
        em.upsert("text", &part(button, "label"), &label)
    })
}

pub fn patch_button<W: Write>(em: &mut Emitter<W>, button: &ControlState) -> io::Result<()> {
    let class = Prop::val("class", back_class(button));
    em.patch("view", &part(button, "back"), &[class])
}

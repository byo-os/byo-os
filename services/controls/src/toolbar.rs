//! Buttons that are bubbles, and groups of them that share one. See `BUTTONS.md`.

use std::collections::HashMap;
use std::io::{self, Write};
use std::sync::atomic::{AtomicU32, Ordering};

use byo::emitter::Emitter;
use byo::protocol::Prop;

use crate::bars::Place;
use crate::expand::sign_of;
use crate::keys;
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

/// What a bubble is, if it is `solid`, too. Only what can be pressed is one. Otherwise there is
/// just its outline.
pub fn bubble_skins(name: &str, is_disabled: bool, is_solid: bool) -> String {
    let is = format!("skin-{name}");
    match (is_disabled, is_solid) {
        (true, true) => format!("{is} {is}-disabled {is}-solid-disabled"),
        (true, false) => format!("{is} {is}-disabled"),
        (false, true) => format!("{is} {is}-solid"),
        (false, false) => is,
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
    let is_solid = is_set(&group.props, SOLID);
    let skins = bubble_skins("group", group.disabled, is_solid);
    // Where nothing separates them, what is selected has to stand out from it.
    let has_lines = is_set(&group.props, "separators") && !group.disabled && !is_solid;
    let lines = if has_lines { "skin-group-lines" } else { "" };
    let shown = hidden(group);
    format!("flex-row h-tool shrink-0 overflow-clip {skins} {lines} {class} {shown}")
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
    // Tab goes to one of the buttons, and arrows to the others.
    let mut props = vec![
        Prop::val("class", group_class(group)),
        Prop::flag("focus-group"),
    ];
    if group.props.contains_key(IN_BAR) {
        props.push(Prop::val("events", "resize"));
    }
    props.extend(place_props(&group.props));
    props
}

/// How high buttons are in a toolbar, as the theme says
static HEIGHT: AtomicU32 = AtomicU32::new(USUAL_HEIGHT);
const USUAL_HEIGHT: u32 = 32;

/// `None` is for what it is without a theme. Returns whether icons have another size now.
pub fn set_height(height: Option<f64>) -> bool {
    let height = height.map_or(USUAL_HEIGHT, |h| h.clamp(18.0, 44.0).round() as u32);
    HEIGHT.swap(height, Ordering::Relaxed) != height
}

/// Icons have to fit into lower buttons.
fn icon_size(is_small: bool) -> u32 {
    let usual = if is_small { 20 } else { 24 };
    usual.min(HEIGHT.load(Ordering::Relaxed) - 4)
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
    let has_picture = props.contains_key("icon") || sign_of(button).is_some();
    let width = match (has_picture, is_alone) {
        (true, true) => "w-tool",
        (true, false) if props[GROUP_SIZE] == "sm" => "w-9",
        (true, false) => "w-tool-wide",
        _ => "px-3",
    };
    let is_solid = is_set(props, SOLID);
    let mut skins = match tone(button) {
        _ if !is_alone => "skin-group-item".to_owned(),
        Some("accent") => "skin-bubble skin-bubble-accent".to_owned(),
        Some("danger") => "skin-bubble skin-bubble-danger".to_owned(),
        // Deeper than the others
        Some("quiet") if !is_solid => "skin-bubble skin-bubble-quiet".to_owned(),
        _ => bubble_skins("bubble", button.disabled, is_solid),
    };
    let is_plain = matches!(tone(button), None | Some("quiet"));
    if is_alone && is_plain && !button.disabled && is_set(props, "raised") {
        skins.push_str(" skin-bubble-raised");
    }
    let (height, width) = match (props.get("size").map(String::as_str), is_alone) {
        (Some("sm"), true) => ("h-7", if width == "w-tool" { "w-7" } else { "px-2.5" }),
        (Some("lg"), true) => ("h-10", if width == "w-tool" { "w-10" } else { "px-4" }),
        (Some("xl"), true) => ("h-12", if width == "w-tool" { "w-12" } else { "px-5" }),
        _ => ("h-tool", width),
    };
    // What the app says about its place and size counts more. Toolbars decide that themselves.
    let class = match is_alone && !props.contains_key(IN_BAR) {
        true => props.get("class").map_or("", String::as_str),
        false => "",
    };
    format!(
        "relative flex-row {height} shrink-0 items-center justify-center {width} {skins} {class} {}",
        hidden(button)
    )
}

/// What is behind the icon
fn back_class(button: &ControlState) -> String {
    let is_alone = !button.props.contains_key(GROUP_SIZE);
    let place = if is_alone {
        "inset-0"
    } else {
        "inset-tool-back"
    };
    let is_pressed = button.pressed() || is_set(&button.props, "pressed");
    let state = match (is_pressed, button.hover()) {
        _ if button.disabled => "",
        _ if is_set(&button.props, "selected") => "skin-bubble-selected",
        (true, _) if tone(button).is_some() => "skin-bubble-toned-pressed",
        (_, true) if tone(button).is_some() => "skin-bubble-toned-hover",
        (true, _) => "skin-bubble-pressed",
        (_, true) => "skin-bubble-hover",
        _ => "",
    };
    // The group cuts off what is outside of it, so this is around what is inside.
    let ring = if button.shows_focus() {
        "skin-button-focus"
    } else {
        ""
    };
    format!("absolute {place} pointer-events-none skin-bubble-back {state} {ring}")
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
    if button.disabled {
        let blur = if button.has_focus { "focus,blur" } else { "" };
        let events = format!("{blur}{resizes}");
        let events = events.trim_start_matches(',');
        if !events.is_empty() {
            root.push(Prop::val("events", events.to_owned()));
        }
    }
    if !button.disabled && !props.contains_key(SAMPLE) {
        root.extend([
            Prop::val("events", format!("{}{resizes}", keys::EVENTS)),
            Prop::val("pointer-events", "auto"),
        ]);
        root.extend(keys::focusable(false));
    }
    let sign = sign_of(button);
    if let Some(label) = props.get("label").filter(|_| sign.is_some()) {
        root.push(Prop::val("aria-label", label.clone()));
    }
    em.upsert_with("view", &part(button, "root"), &root, |em| {
        if props.contains_key(GROUP_LINES) {
            let line =
                "absolute left-[-1px] top-1/4 w-px h-1/2 pointer-events-none skin-group-line";
            em.upsert("view", &part(button, "line"), &[class(line.to_owned())])?;
        }
        em.upsert("view", &part(button, "back"), &[class(back_class(button))])?;
        let faint = if button.disabled { "opacity-35" } else { "" };
        if let Some(sign) = sign {
            let look = format!("relative flex pointer-events-none {faint}");
            return em.upsert_with("view", &part(button, "signs"), &[class(look)], |em| {
                sign.draw_in(em, true, "skin-button-sign", |name| {
                    part(button, &format!("sign-{name}"))
                })
            });
        }
        if let Some(icon) = props.get("icon") {
            let is_small = props.get(GROUP_SIZE).is_some_and(|s| s == "sm");
            let icon = [
                Prop::val("name", icon.clone()),
                Prop::val("size", icon_size(is_small).to_string()),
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
            Some("accent") => "skin-bubble-accent-label",
            Some("danger") => "skin-bubble-danger-label",
            _ if button.disabled => "skin-bubble-label-disabled",
            _ => "",
        };
        let look = format!(
            "relative {size} whitespace-nowrap pointer-events-none skin-bubble-label {color}"
        );
        let label = [Prop::val("content", label), class(look)];
        em.upsert("text", &part(button, "label"), &label)
    })
}

/// Its icon has another size now.
pub fn patch_icon<W: Write>(em: &mut Emitter<W>, button: &ControlState) -> io::Result<()> {
    if !button.props.contains_key("icon") || sign_of(button).is_some() {
        return Ok(());
    }
    let is_small = button.props.get(GROUP_SIZE).is_some_and(|s| s == "sm");
    let size = Prop::val("size", icon_size(is_small).to_string());
    em.patch("icon", &part(button, "icon"), &[size])
}

pub fn patch_button<W: Write>(em: &mut Emitter<W>, button: &ControlState) -> io::Result<()> {
    let class = Prop::val("class", back_class(button));
    em.patch("view", &part(button, "back"), &[class])
}

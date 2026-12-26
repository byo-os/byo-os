//! Buttons that are bubbles, and groups of them that share one. See `BUTTONS.md`.

use std::collections::HashMap;
use std::io::{self, Write};

use byo::emitter::Emitter;
use byo::protocol::Prop;

use crate::state::ControlState;

/// What a button in a group knows about that. An app can't use names like these.
const GROUP_SIZE: &str = "group:size";
const GROUP_LINES: &str = "group:separators";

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

/// Tell a button about the group that it is in.
pub fn put_into(props: &mut HashMap<String, String>, group: &ControlState) {
    let size = group.props.get("size").cloned().unwrap_or_default();
    props.insert(GROUP_SIZE.to_owned(), size);
    if is_set(&group.props, "separators") {
        props.insert(GROUP_LINES.to_owned(), String::new());
    }
}

/// Whether a button looks as they do here
pub fn is_ours(button: &ControlState) -> bool {
    let props = &button.props;
    props.contains_key(GROUP_SIZE) || props.get("variant").is_some_and(|v| v == "bubble")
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

fn group_props(group: &ControlState) -> [Prop; 1] {
    let class = group.props.get("class").map_or("", String::as_str);
    // The line of the first button is cut off, as it is to the left of it.
    let look = look(group.disabled);
    // What is selected has to stand out from it.
    let back = match (group.disabled, is_set(&group.props, "separators")) {
        (true, _) => "",
        (_, true) => "bg-control/50",
        _ => "bg-hover",
    };
    let class = format!("flex-row h-8 shrink-0 rounded-full overflow-clip {back} {look} {class}");
    [Prop::val("class", class)]
}

fn part(state: &ControlState, name: &str) -> String {
    format!("{}-{name}", state.id_prefix)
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
    let back = match is_alone && !button.disabled {
        true => "bg-control/50",
        false => "",
    };
    format!(
        "relative flex-row h-8 shrink-0 items-center justify-center rounded-full {width} {back} {look}"
    )
}

/// What is behind the icon
fn back_class(button: &ControlState) -> String {
    let is_alone = !button.props.contains_key(GROUP_SIZE);
    let place = if is_alone { "inset-0" } else { "inset-1" };
    let color = match (button.pressed(), button.hover()) {
        _ if button.disabled => "bg-control-hover/0 bubble-0",
        _ if is_set(&button.props, "selected") => {
            "bg-accent/25 multicolor:bg-control-hover/60 multicolor:light:bg-raised/80 bubble film-60"
        }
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
    if !button.disabled {
        root.extend([
            Prop::val(
                "events",
                "pointerdown,pointerup,pointerenter,pointerleave,click",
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
        let look = format!("relative text-sm font-medium text-fg whitespace-nowrap {faint}");
        let label = [Prop::val("content", label), class(look)];
        em.upsert("text", &part(button, "label"), &label)
    })
}

pub fn patch_button<W: Write>(em: &mut Emitter<W>, button: &ControlState) -> io::Result<()> {
    let class = Prop::val("class", back_class(button));
    em.patch("view", &part(button, "back"), &[class])
}

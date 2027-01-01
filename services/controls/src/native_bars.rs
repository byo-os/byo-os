//! Toolbars, groups of buttons and bubbles that the platform draws. What is in them, and where, is up to the same code as
//! for ours. See “Toolbars” in `platforms/WIDGETS.md`.

use std::io;

use byo::emitter::Emitter;
use byo::protocol::Prop;
use byo_kit::native::Native;

use crate::state::{ControlKind, ControlState};
use crate::toolbar::{self, Spot};

/// Whether a button or group that isn't an ordinary one is a widget now
pub fn is_widget(native: &Native, state: &ControlState) -> bool {
    let kind = match state.kind() {
        ControlKind::ButtonGroup => "button-group",
        _ => "button",
    };
    let style = match toolbar::spot(state).is_in_bar {
        true => "toolbar",
        false => "bubble",
    };
    native.has(kind) && native.has(style)
}

/// What a button has in addition to others
pub fn button(state: &ControlState) -> Vec<Prop> {
    let spot = toolbar::spot(state);
    let mut all = place(&spot);
    if !spot.is_in_bar && !spot.is_in_group {
        all.push(Prop::val("variant", "bubble"));
    }
    if let Some(at) = spot.at {
        all.push(Prop::val("spot", at));
    }
    let tone = state.props.get("tone").filter(|t| !t.is_empty());
    all.extend(tone.map(|tone| Prop::val("tone", tone.clone())));
    for (name, is_so) in [
        ("navigation", spot.is_navigation),
        ("overflow", spot.is_overflow),
        ("selected", toolbar::is_set(&state.props, "selected")),
    ] {
        all.extend(is_so.then(|| Prop::flag(name)));
    }
    all
}

/// What is the same for a button and a group
fn place(spot: &Spot) -> Vec<Prop> {
    let mut all = Vec::new();
    for (name, is_so) in [
        ("toolbar", spot.is_in_bar),
        ("solid", spot.is_solid),
        ("caption", spot.has_caption),
    ] {
        all.extend(is_so.then(|| Prop::flag(name)));
    }
    all.extend(spot.order.map(|order| Prop::val("order", order)));
    all
}

fn group(state: &ControlState) -> Vec<Prop> {
    let spot = toolbar::spot(state);
    let own = state.props.get("class").map_or("", String::as_str);
    let own = if spot.is_in_bar { "" } else { own };
    let class = format!("flex-row items-center shrink-0 {own} {}", spot.hidden);
    let mut all = vec![
        Prop::val("widget", "button-group"),
        Prop::val("class", class),
        // Tab goes to one of the buttons, and arrows to the others.
        Prop::flag("focus-group"),
    ];
    let label = state.props.get("label").filter(|l| !l.is_empty());
    all.extend(label.map(|label| Prop::val("label", label.clone())));
    all.extend(place(&spot));
    for (name, is_so) in [
        ("separators", toolbar::is_set(&state.props, "separators")),
        ("disabled", state.disabled),
    ] {
        all.extend(is_so.then(|| Prop::flag(name)));
    }
    all.extend(spot.is_in_bar.then(|| Prop::val("events", "resize")));
    all
}

/// A group with the place for its buttons, as part of an expansion
pub fn expand_group<W: io::Write>(em: &mut Emitter<W>, state: &ControlState) -> io::Result<()> {
    em.upsert_with("native", &toolbar::root(state), &group(state), |em| {
        em.slot_push("_")?;
        em.pop()
    })
}

pub fn patch_group<W: io::Write>(em: &mut Emitter<W>, state: &ControlState) -> io::Result<()> {
    em.upsert("native", &toolbar::root(state), &group(state))
}

/// Keep what says how large something is and how far from its edge its content begins. The platform decides about colors
/// and lines.
pub fn frame(classes: &str) -> String {
    let is_look = |class: &&str| {
        let class = class.rsplit(':').next().unwrap_or(class);
        let starts = ["bg-", "border", "skin-", "shadow", "relief", "text-"];
        starts.iter().any(|start| class.starts_with(start))
    };
    let kept = classes.split_whitespace().filter(|class| !is_look(class));
    kept.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_have_no_looks() {
        let all = "w-full h-toolbar px-safe-or-3 border-t md:border-line bg-surface gap-2";
        assert_eq!(frame(all), "w-full h-toolbar px-safe-or-3 gap-2");
    }
}

//! What the compositor does by itself, as the settings say: larger, other colors, and keys and pointers for hands that need it.
//! See `system/compositor/ACCESSIBILITY.md`.

use byo::Prop;
use byo_kit::out::{flag, val};

use crate::draw::Made;
use crate::hub::{Hub, Place};

/// How much of the screen a docked magnifier has
const DOCKED: f64 = 0.3;
const MOST: f64 = 12.0;

pub fn update(hub: &Hub, made: &mut Made, caret: Option<Place>) {
    let out = &hub.out;
    made.have("zoom", "zoom", zoom(hub, caret), out);
    let is_docked = hub.is("zoom") && hub.get("zoom-kind") == "docked";
    let inset = is_docked.then(|| vec![val("bottom", format!("{:.0}", docked(hub)))]);
    made.have("screen-inset", "zoom-inset", inset, out);
    made.have("color-filter", "colors", colors(hub), out);
    made.have("key-filter", "typing", keys(hub), out);
    made.have("pointer-filter", "mouse", pointer(hub), out);
}

fn docked(hub: &Hub) -> f64 {
    let height = hub.screens.main().map_or(800.0, |s| s.whole().height);
    (height * DOCKED).round()
}

fn zoom(hub: &Hub, caret: Option<Place>) -> Option<Vec<Prop>> {
    if !hub.is("zoom") {
        return None;
    }
    let scale = hub.number("zoom-scale").clamp(1.0, MOST);
    let kind = match hub.get("zoom-kind") {
        kind @ ("lens" | "docked") => kind,
        _ => "full",
    };
    let mut props = vec![val("scale", scale.to_string()), val("kind", kind)];
    match kind {
        "lens" => props.extend([val("width", "520"), val("height", "320")]),
        "docked" => props.push(val("height", docked(hub).to_string())),
        _ => {}
    }
    let filter = hub.get("zoom-filter");
    if !filter.is_empty() {
        props.push(val("filter", filter));
    }
    if !hub.is("zoom-smooth") {
        props.push(val("smoothing", "pixels"));
    }
    if let Some(place) = caret.filter(|_| hub.is("zoom-follow")) {
        let (x, y) = crate::hub::middle(place);
        props.push(val("at-x", format!("{x:.0}")));
        props.push(val("at-y", format!("{y:.0}")));
    }
    Some(props)
}

fn colors(hub: &Hub) -> Option<Vec<Prop>> {
    let invert = match hub.get("invert") {
        "smart" => "smart-invert",
        "all" => "invert",
        _ => "",
    };
    let filter = format!("{} {invert}", hub.get("color-filter"));
    let filter = filter.trim();
    let white = hub.number("white-point").clamp(0.1, 1.0);
    if filter.is_empty() && white >= 1.0 {
        return None;
    }
    let mut props = vec![
        val("filter", filter),
        val("intensity", hub.number("color-intensity").to_string()),
    ];
    if filter.contains("tint") {
        props.push(val("color", hub.get("color-tint")));
    }
    if white < 1.0 {
        props.push(val("white", white.to_string()));
    }
    Some(props)
}

fn keys(hub: &Hub) -> Option<Vec<Prop>> {
    let mut props = Vec::new();
    if hub.is("sticky-keys") {
        props.push(flag("sticky"));
    }
    for (key, prop) in [("slow-keys", "slow"), ("bounce-keys", "bounce")] {
        if hub.number(key) > 0.0 {
            props.push(val(prop, hub.number(key).to_string()));
        }
    }
    match hub.number("key-repeat-delay") {
        _ if !hub.is("key-repeat") => props.push(val("repeat", "off")),
        delay if delay > 0.0 => props.push(val("repeat", delay.to_string())),
        _ => {}
    }
    if hub.is("mouse-keys") {
        props.push(val(
            "mouse-keys",
            hub.number("mouse-keys-speed").to_string(),
        ));
    }
    (!props.is_empty()).then_some(props)
}

fn pointer(hub: &Hub) -> Option<Vec<Prop>> {
    let all = [
        ("steady", 0.0),
        ("hold-still", 0.0),
        ("double-click", 500.0),
        ("click-distance", 0.0),
    ];
    let changed = all.into_iter().filter(|(key, usual)| {
        let now = hub.number(key);
        now > 0.0 && now != *usual
    });
    let props: Vec<Prop> = changed.map(|(key, _)| val(key, hub.get(key))).collect();
    (!props.is_empty()).then_some(props)
}

/// The shortcuts that turn things on and off. Returns whether it was one of them.
pub fn shortcut(hub: &mut Hub, id: &str) -> bool {
    let turn = |hub: &mut Hub, key: &str| {
        let is_on = hub.is(key);
        hub.set(key, if is_on { "false" } else { "true" });
    };
    let scale = hub.number("zoom-scale").clamp(1.0, MOST);
    match id {
        "shortcut-reader" => turn(hub, "reader"),
        "shortcut-zoom" => turn(hub, "zoom"),
        "shortcut-zoom-in" if !hub.is("zoom") => hub.set("zoom", "true"),
        "shortcut-zoom-in" => hub.set("zoom-scale", &larger(scale, 1.25).to_string()),
        "shortcut-zoom-out" if scale <= 1.25 => hub.set("zoom", "false"),
        "shortcut-zoom-out" => hub.set("zoom-scale", &larger(scale, 0.8).to_string()),
        "shortcut-invert" => {
            let new = if hub.get("invert").is_empty() {
                "smart"
            } else {
                ""
            };
            hub.set("invert", new);
        }
        "shortcut-focus" => {
            let new = if hub.get("focus-mode").is_empty() {
                "window"
            } else {
                ""
            };
            hub.set("focus-mode", new);
        }
        _ => return false,
    }
    true
}

fn larger(scale: f64, by: f64) -> f64 {
    ((scale * by * 100.0).round() / 100.0).clamp(1.25, MOST)
}

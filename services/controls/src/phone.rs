//! Whether something is on a phone. The orchestrator says so for each object with `?expand`, and asks again if it is
//! somewhere else, as one screen can be a phone and another one not. See `PHONES.md`.

use std::collections::HashMap;

use byo::protocol::Prop;
use byo_kit::device;

/// How far from the left edge of the screen a finger can start to go back, in logical pixels. The compositor
/// doesn't scroll anything with such a finger either.
pub const EDGE: f64 = 24.0;

/// `props` are those that an object was asked for with.
pub fn is_on(props: &HashMap<String, String>) -> bool {
    props.get("device").is_some_and(|d| device::is_small(d))
}

/// Whether a finger does something to an object that is on a phone or not. There, the mouse is one, too, so that one
/// can try things out.
pub fn is_finger(is_on_phone: bool, props: &[Prop]) -> bool {
    is_on_phone || props.iter().any(is_touch)
}

fn is_touch(prop: &Prop) -> bool {
    matches!(prop, Prop::Value { key, value } if key == "pointer-type" && &**value == "touch")
}

//! Whether all of this is on a phone. The `appearance` object says so, and what is drawn in very different
//! places depends on it. See `PHONES.md`.

use std::cell::Cell;

use byo::protocol::Prop;

/// How far from the left edge of the screen a finger can start to go back, in logical pixels. The compositor
/// doesn't scroll anything with such a finger either.
pub const EDGE: f64 = 24.0;

// There is one screen for the whole program, which only has one thread. Each test has its own.
thread_local!(static IS_ON: Cell<bool> = const { Cell::new(false) });

pub fn is_on() -> bool {
    IS_ON.get()
}

/// Returns whether that is something new.
pub fn set(is_on: bool) -> bool {
    IS_ON.replace(is_on) != is_on
}

/// Whether a finger does this. On a phone, the mouse is one, too, so that one can try things out.
pub fn is_finger(props: &[Prop]) -> bool {
    is_on() || props.iter().any(is_touch)
}

fn is_touch(prop: &Prop) -> bool {
    matches!(prop, Prop::Value { key, value } if key == "pointer-type" && &**value == "touch")
}

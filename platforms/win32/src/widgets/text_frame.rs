//! `text-frame`: what is around the text of a field. The text daemon has the text.

use super::*;

const BORDER: i32 = 6;
const FOCUSED: i32 = 3;

pub fn size(_: &Drawing) -> [i32; 2] {
    [0; 2]
}

pub fn draw(d: &mut Drawing) {
    let state = if d.props.has("disabled") {
        DISABLED
    } else if d.props.has("focused") {
        FOCUSED
    } else {
        NORMAL
    };
    let [width, height] = d.size;
    d.part(Class::Edit, (BORDER, state), [0, 0, width, height]);
}

/// Pointers are for the text in front of it.
pub fn hit(_: &Drawing, _: i32, _: i32) -> Option<usize> {
    None
}

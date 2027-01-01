//! `list-item`: what is behind a row of a list, as in Explorer. All that is in it is from the app.

use super::*;

/// The list knows its size.
pub fn size(_: &Drawing) -> [i32; 2] {
    [0, 0]
}

pub fn draw(d: &mut Drawing) {
    let [width, height] = d.size;
    let state = source_item::state(d, d.props.has("focused"));
    if state != NORMAL {
        d.part(
            Class::TreeView,
            (source_item::ROW, state),
            [0, 0, width, height],
        );
    }
}

/// The engine gets its pointers.
pub fn hit(_: &Drawing, _: i32, _: i32) -> Option<usize> {
    None
}

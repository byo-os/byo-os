//! The shape of the pointer, by its name in CSS

use byo_winui_bindings::*;
use windows_core::{Interface, Result};

fn shape(name: &str) -> InputSystemCursorShape {
    match name {
        "pointer" | "grab" | "grabbing" => InputSystemCursorShape::Hand,
        "text" | "vertical-text" => InputSystemCursorShape::IBeam,
        "wait" => InputSystemCursorShape::Wait,
        "progress" => InputSystemCursorShape::AppStarting,
        "crosshair" | "cell" => InputSystemCursorShape::Cross,
        "help" => InputSystemCursorShape::Help,
        "not-allowed" | "no-drop" => InputSystemCursorShape::UniversalNo,
        "move" | "all-scroll" => InputSystemCursorShape::SizeAll,
        "ew-resize" | "col-resize" | "e-resize" | "w-resize" => {
            InputSystemCursorShape::SizeWestEast
        }
        "ns-resize" | "row-resize" | "n-resize" | "s-resize" => {
            InputSystemCursorShape::SizeNorthSouth
        }
        "nwse-resize" | "nw-resize" | "se-resize" => InputSystemCursorShape::SizeNorthwestSoutheast,
        "nesw-resize" | "ne-resize" | "sw-resize" => InputSystemCursorShape::SizeNortheastSouthwest,
        _ => InputSystemCursorShape::Arrow,
    }
}

/// Show it over all of a window. WinUI has none that is invisible, so that is an arrow, too.
pub fn show(root: &Canvas, name: &str) -> Result<()> {
    let cursor: InputCursor = InputSystemCursor::Create(shape(name))?.cast()?;
    root.cast::<IUIElementProtected>()?
        .SetProtectedCursor(&cursor)
}

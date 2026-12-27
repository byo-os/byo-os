//! What can be set, in the domain `editor`. Which files were open last is there, too, but that isn't
//! something to set.

use byo_kit::settings::{Card, Control, setting};

/// The monospaced font of the system, as `font-well` calls it. The other one is an empty text.
pub const MONO: &str = "monospace";

const FONT: Control = Control::Font {
    size: "font-size",
    category: "",
};

pub static CARDS: [Card; 2] = [
    Card {
        title: "Plain text",
        settings: &[
            setting("font-family", MONO, "Font", "", FONT),
            setting("font-size", "14", "", "", Control::Hidden),
            setting("wrap", "true", "Wrap lines", "", Control::Switch),
        ],
    },
    Card {
        title: "Windows",
        settings: &[setting(
            "open-in-tabs",
            "false",
            "Open files in tabs",
            "Instead of windows of their own",
            Control::Switch,
        )],
    },
];

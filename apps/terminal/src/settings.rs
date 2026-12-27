//! What can be set, in the domain `terminal`. `TERMINAL.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "terminal";

const FONT: Control = Control::Font {
    size: "font-size",
    category: "monospace",
};

/// The compositor doesn't keep more.
const LINES: Control = Control::Select(&[
    ("0", "Nothing"),
    ("1000", "1,000 lines"),
    ("5000", "5,000 lines"),
    ("10000", "10,000 lines"),
]);

pub static CARDS: [Card; 2] = [
    Card {
        title: "",
        settings: &[
            setting("font-family", "", "Font", "", FONT),
            setting("font-size", "14", "", "", Control::Hidden),
            setting(
                "scrollback",
                "10000",
                "Keep what was before",
                "To scroll back to it",
                LINES,
            ),
        ],
    },
    Card {
        title: "",
        settings: &[
            setting(
                "folder",
                "",
                "Start in",
                "",
                Control::Folder("Your home folder"),
            ),
            setting(
                "shell",
                "",
                "Shell",
                "For new tabs",
                Control::Field("The usual one"),
            ),
            setting(
                "confirm",
                "true",
                "Ask before closing",
                "If something is still running",
                Control::Switch,
            ),
        ],
    },
];

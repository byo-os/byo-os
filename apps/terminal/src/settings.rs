//! What can be set, in the domain `terminal`. `TERMINAL.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "terminal";

const FONT: Control = Control::Font {
    size: "font-size",
    category: "monospace",
};

/// The compositor doesn't keep more.
const LINES: Control = Control::Select(&[
    ("0", "None"),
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
                "Scrollback",
                "Output that you can scroll back to",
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
                "New windows open in",
                "",
                Control::Folder("Home folder"),
            ),
            setting(
                "shell",
                "",
                "Shell",
                "Applies to new tabs",
                Control::Field("Default"),
            ),
            setting(
                "confirm",
                "true",
                "Confirm before closing",
                "When a program is still running",
                Control::Switch,
            ),
        ],
    },
];

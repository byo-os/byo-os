//! What can be set, in the domain `terminal`. `TERMINAL.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

pub const DOMAIN: &str = "terminal";

const FONT: Control = Control::Font {
    size: "font-size",
    category: "monospace",
};

/// The compositor doesn't keep more.
const LINES: Control = Control::Select(&[
    ("0", tr_later!("None")),
    ("1000", tr_later!("1,000 lines")),
    ("5000", tr_later!("5,000 lines")),
    ("10000", tr_later!("10,000 lines")),
]);

pub static CARDS: [Card; 2] = [
    Card {
        title: "",
        settings: &[
            setting("font-family", "", tr_later!("Font"), "", FONT),
            setting("font-size", "14", "", "", Control::Hidden),
            setting(
                "scrollback",
                "10000",
                tr_later!("Scrollback"),
                tr_later!("Output that you can scroll back to"),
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
                tr_later!("New windows open in"),
                "",
                Control::Folder(tr_later!("Home folder")),
            ),
            setting(
                "shell",
                "",
                // Translators: The program that reads commands, such as bash
                tr_later!("Shell"),
                tr_later!("Applies to new tabs"),
                Control::Field(tr_later!("Default")),
            ),
            setting(
                "confirm",
                "true",
                tr_later!("Confirm before closing"),
                tr_later!("When a program is still running"),
                Control::Switch,
            ),
        ],
    },
];

//! What can be set, in the domain `terminal`. `TERMINAL.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "terminal";

/// `byo-fonts` says which ones there are.
const FONTS: Control = Control::Select(&[("", "Usual one")]);

const SIZES: Control = Control::Select(&[
    ("10", "10"),
    ("12", "12"),
    ("14", "14"),
    ("16", "16"),
    ("18", "18"),
    ("20", "20"),
    ("24", "24"),
]);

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
            setting("font-family", "", "Font", "", FONTS),
            setting("font-size", "14", "Size", "", SIZES),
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

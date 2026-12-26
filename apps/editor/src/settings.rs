//! What can be set, in the domain `editor`. Which files were open last is there, too, but that isn't
//! something to set.

use byo_kit::settings::{Card, Control, setting};

const SIZES: Control = Control::Select(&[
    ("10", "10"),
    ("12", "12"),
    ("14", "14"),
    ("16", "16"),
    ("18", "18"),
    ("20", "20"),
    ("24", "24"),
    ("32", "32"),
]);

pub static CARDS: [Card; 2] = [
    Card {
        title: "Plain text",
        settings: &[
            setting(
                "monospace",
                "true",
                "Monospaced font",
                "All letters are as wide as each other",
                Control::Switch,
            ),
            setting("font-size", "14", "Size", "", SIZES),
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

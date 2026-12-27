//! What can be set, in the domain `passwords`. `PASSWORDS.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "passwords";

/// In minutes
const TIMES: Control = Control::Select(&[
    ("1", "1 minute"),
    ("5", "5 minutes"),
    ("10", "10 minutes"),
    ("30", "30 minutes"),
    ("60", "1 hour"),
    ("0", "Never"),
]);

const LENGTHS: Control = Control::Select(&[
    ("12", "12 characters"),
    ("16", "16 characters"),
    ("20", "20 characters"),
    ("32", "32 characters"),
    ("64", "64 characters"),
]);

pub static CARDS: [Card; 2] = [
    Card {
        title: "",
        settings: &[setting(
            "lock-after",
            "10",
            "Lock automatically after",
            "",
            TIMES,
        )],
    },
    Card {
        title: "New passwords",
        settings: &[
            setting("length", "20", "Length", "", LENGTHS),
            setting("symbols", "true", "Include symbols", "", Control::Switch),
            setting(
                "readable",
                "false",
                "Avoid similar characters",
                "Such as 0 and O",
                Control::Switch,
            ),
        ],
    },
];

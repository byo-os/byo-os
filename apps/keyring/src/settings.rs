//! What can be set, in the domain `passwords`. `PASSWORDS.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

pub const DOMAIN: &str = "passwords";

/// In minutes
const TIMES: Control = Control::Select(&[
    ("1", tr_later!("1 minute")),
    ("5", tr_later!("5 minutes")),
    ("10", tr_later!("10 minutes")),
    ("30", tr_later!("30 minutes")),
    ("60", tr_later!("1 hour")),
    ("0", tr_later!("Never")),
]);

const LENGTHS: Control = Control::Select(&[
    ("12", tr_later!("12 characters")),
    ("16", tr_later!("16 characters")),
    ("20", tr_later!("20 characters")),
    ("32", tr_later!("32 characters")),
    ("64", tr_later!("64 characters")),
]);

pub static CARDS: [Card; 2] = [
    Card {
        title: "",
        settings: &[setting(
            "lock-after",
            "10",
            tr_later!("Lock automatically after"),
            "",
            TIMES,
        )],
    },
    Card {
        title: tr_later!("New passwords"),
        settings: &[
            setting("length", "20", tr_later!("Length"), "", LENGTHS),
            setting(
                "symbols",
                "true",
                tr_later!("Include symbols"),
                "",
                Control::Switch,
            ),
            setting(
                "readable",
                "false",
                tr_later!("Avoid similar characters"),
                tr_later!("Such as 0 and O"),
                Control::Switch,
            ),
        ],
    },
];

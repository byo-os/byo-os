//! What can be set, in the domain `reminders`. `CALENDAR.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

pub const DOMAIN: &str = "reminders";

/// What is there besides lists
const PLACES: Control = Control::Select(&[
    ("today", tr_later!("Today")),
    // Translators: The list of reminders with a date
    ("scheduled", tr_later!("Scheduled")),
    ("all", tr_later!("All")),
    ("flagged", tr_later!("Flagged")),
]);

/// The lists are only known later.
const LISTS: Control = Control::Select(&[("", tr_later!("First list"))]);

/// How many minutes before the day begins, so those on the day itself are less than 0
const HOURS: Control = Control::Select(&[
    ("-420", tr_later!("At 7:00")),
    ("-480", tr_later!("At 8:00")),
    ("-540", tr_later!("At 9:00")),
    ("-600", tr_later!("At 10:00")),
    ("-720", tr_later!("At 12:00")),
    ("-1080", tr_later!("At 18:00")),
    ("none", tr_later!("Never")),
]);

pub static CARDS: [Card; 2] = [
    Card {
        title: "",
        settings: &[
            setting("start", "today", tr_later!("Default view"), "", PLACES),
            setting(
                "completed",
                "false",
                tr_later!("Show completed reminders"),
                "",
                Control::Switch,
            ),
        ],
    },
    Card {
        title: tr_later!("New reminders"),
        settings: &[
            setting(
                "list",
                "",
                tr_later!("Default list"),
                tr_later!("If no list is selected"),
                LISTS,
            ),
            setting(
                "remind-at",
                "-540",
                tr_later!("Remind me"),
                tr_later!("For reminders with a date but no time"),
                HOURS,
            ),
        ],
    },
];

//! What can be set, in the domain `reminders`. `CALENDAR.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "reminders";

/// What is there besides lists
const PLACES: Control = Control::Select(&[
    ("today", "Today"),
    ("scheduled", "Scheduled"),
    ("all", "All"),
    ("flagged", "Flagged"),
]);

/// The lists are only known later.
const LISTS: Control = Control::Select(&[("", "First list")]);

/// How many minutes before the day begins, so those on the day itself are less than 0
const HOURS: Control = Control::Select(&[
    ("-420", "At 7:00"),
    ("-480", "At 8:00"),
    ("-540", "At 9:00"),
    ("-600", "At 10:00"),
    ("-720", "At 12:00"),
    ("-1080", "At 18:00"),
    ("none", "Never"),
]);

pub static CARDS: [Card; 2] = [
    Card {
        title: "",
        settings: &[
            setting("start", "today", "Default view", "", PLACES),
            setting(
                "completed",
                "false",
                "Show completed reminders",
                "",
                Control::Switch,
            ),
        ],
    },
    Card {
        title: "New reminders",
        settings: &[
            setting("list", "", "Default list", "If no list is selected", LISTS),
            setting(
                "remind-at",
                "-540",
                "Remind me",
                "For reminders with a date but no time",
                HOURS,
            ),
        ],
    },
];

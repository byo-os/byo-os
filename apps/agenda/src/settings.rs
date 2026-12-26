//! What can be set, in the domain `calendar`. `CALENDAR.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "calendar";

const VIEWS: Control = Control::Select(&[("month", "Month"), ("week", "Week"), ("day", "Day")]);

const DAYS: Control = Control::Select(&[
    ("auto", "As in this language"),
    ("monday", "Monday"),
    ("saturday", "Saturday"),
    ("sunday", "Sunday"),
]);

const LENGTHS: Control = Control::Select(&[
    ("15", "15 minutes"),
    ("30", "30 minutes"),
    ("45", "45 minutes"),
    ("60", "1 hour"),
    ("90", "1½ hours"),
    ("120", "2 hours"),
]);

const TIMES: Control = Control::Select(&[
    ("none", "Never"),
    ("0", "When they begin"),
    ("5", "5 minutes before"),
    ("10", "10 minutes before"),
    ("30", "30 minutes before"),
    ("60", "1 hour before"),
    ("1440", "1 day before"),
]);

pub static CARDS: [Card; 2] = [
    Card {
        title: "",
        settings: &[
            setting("view", "month", "Open with", "", VIEWS),
            setting("week-starts-on", "auto", "First day of the week", "", DAYS),
        ],
    },
    Card {
        title: "New events",
        settings: &[
            setting("length", "60", "How long they are", "", LENGTHS),
            setting(
                "remind",
                "10",
                "Remind of them",
                "Not if they take all day",
                TIMES,
            ),
        ],
    },
];

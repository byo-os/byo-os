//! What can be set, in the domain `calendar`. `CALENDAR.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

pub const DOMAIN: &str = "calendar";

const VIEWS: Control = Control::Select(&[
    ("month", tr_later!("Month")),
    ("week", tr_later!("Week")),
    ("day", tr_later!("Day")),
]);

const DAYS: Control = Control::Select(&[
    ("auto", tr_later!("Automatic")),
    ("monday", tr_later!("Monday")),
    ("saturday", tr_later!("Saturday")),
    ("sunday", tr_later!("Sunday")),
]);

const LENGTHS: Control = Control::Select(&[
    ("15", tr_later!("15 minutes")),
    ("30", tr_later!("30 minutes")),
    ("45", tr_later!("45 minutes")),
    ("60", tr_later!("1 hour")),
    ("90", tr_later!("1½ hours")),
    ("120", tr_later!("2 hours")),
]);

const TIMES: Control = Control::Select(&[
    ("none", tr_later!("None")),
    ("0", tr_later!("At time of event")),
    ("5", tr_later!("5 minutes before")),
    ("10", tr_later!("10 minutes before")),
    ("30", tr_later!("30 minutes before")),
    ("60", tr_later!("1 hour before")),
    ("1440", tr_later!("1 day before")),
]);

pub static CARDS: [Card; 2] = [
    Card {
        title: "",
        settings: &[
            setting("view", "month", tr_later!("Default view"), "", VIEWS),
            setting(
                "week-starts-on",
                "auto",
                tr_later!("First day of the week"),
                "",
                DAYS,
            ),
        ],
    },
    Card {
        title: tr_later!("New events"),
        settings: &[
            setting("length", "60", tr_later!("Duration"), "", LENGTHS),
            setting(
                "remind",
                "10",
                // Translators: When to be reminded of an event
                tr_later!("Alert"),
                tr_later!("Not for all-day events"),
                TIMES,
            ),
        ],
    },
];

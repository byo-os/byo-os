//! What can be set, in the domain `mail`, which `byo-mail` reads as well. `MAIL.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

pub const DOMAIN: &str = "mail";

const TIMES: Control = Control::Select(&[
    ("1", tr_later!("Every minute")),
    ("5", tr_later!("Every 5 minutes")),
    ("15", tr_later!("Every 15 minutes")),
    ("30", tr_later!("Every 30 minutes")),
    ("60", tr_later!("Every hour")),
]);

const DELAYS: Control = Control::Select(&[
    ("0", tr_later!("Off")),
    ("5", tr_later!("5 seconds")),
    ("10", tr_later!("10 seconds")),
    ("30", tr_later!("30 seconds")),
]);

const PICTURES: Control = Control::Select(&[
    ("always", tr_later!("Always")),
    // Translators: An option in the settings: ask each time
    ("ask", tr_later!("Ask")),
    ("never", tr_later!("Never")),
]);

pub static CARDS: [Card; 3] = [
    Card {
        title: "",
        settings: &[
            setting(
                "check-every",
                "5",
                tr_later!("Check for new mail"),
                tr_later!("For servers that don’t announce new mail"),
                TIMES,
            ),
            setting(
                "notify",
                "true",
                tr_later!("Notifications for new mail"),
                "",
                Control::Switch,
            ),
        ],
    },
    Card {
        // Translators: A heading above settings for reading mail
        title: tr_later!("Reading"),
        settings: &[
            setting(
                "conversations",
                "true",
                tr_later!("Organize by conversation"),
                "",
                Control::Switch,
            ),
            setting(
                "pictures",
                "ask",
                tr_later!("Load remote images"),
                tr_later!("Senders can tell when you read their messages"),
                PICTURES,
            ),
        ],
    },
    Card {
        // Translators: Settings for writing messages
        title: tr_later!("Composing"),
        settings: &[setting(
            "send-delay",
            "10",
            tr_later!("Undo send delay"),
            "",
            DELAYS,
        )],
    },
];

//! What can be set, in the domain `mail`, which `byo-mail` reads as well. `MAIL.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "mail";

const TIMES: Control = Control::Select(&[
    ("1", "Every minute"),
    ("5", "Every 5 minutes"),
    ("15", "Every 15 minutes"),
    ("30", "Every 30 minutes"),
    ("60", "Every hour"),
]);

const DELAYS: Control = Control::Select(&[
    ("0", "Not at all"),
    ("5", "For 5 seconds"),
    ("10", "For 10 seconds"),
    ("30", "For 30 seconds"),
]);

const PICTURES: Control = Control::Select(&[
    ("always", "Always"),
    ("ask", "If I ask for them"),
    ("never", "Never"),
]);

pub static CARDS: [Card; 3] = [
    Card {
        title: "",
        settings: &[
            setting(
                "check-every",
                "5",
                "Get new mail",
                "Only if the server doesn’t say when there is some",
                TIMES,
            ),
            setting(
                "notify",
                "true",
                "Notifications about new mail",
                "",
                Control::Switch,
            ),
        ],
    },
    Card {
        title: "Reading",
        settings: &[
            setting(
                "conversations",
                "true",
                "Show conversations as one",
                "",
                Control::Switch,
            ),
            setting(
                "pictures",
                "ask",
                "Load pictures of websites",
                "Senders can see from them that you read their mail",
                PICTURES,
            ),
        ],
    },
    Card {
        title: "Writing",
        settings: &[setting(
            "send-delay",
            "10",
            "Sending can be undone",
            "",
            DELAYS,
        )],
    },
];

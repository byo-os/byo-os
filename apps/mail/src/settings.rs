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
    ("0", "Off"),
    ("5", "5 seconds"),
    ("10", "10 seconds"),
    ("30", "30 seconds"),
]);

const PICTURES: Control =
    Control::Select(&[("always", "Always"), ("ask", "Ask"), ("never", "Never")]);

pub static CARDS: [Card; 3] = [
    Card {
        title: "",
        settings: &[
            setting(
                "check-every",
                "5",
                "Check for new mail",
                "For servers that don’t announce new mail",
                TIMES,
            ),
            setting(
                "notify",
                "true",
                "Notifications for new mail",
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
                "Organize by conversation",
                "",
                Control::Switch,
            ),
            setting(
                "pictures",
                "ask",
                "Load remote images",
                "Senders can tell when you read their messages",
                PICTURES,
            ),
        ],
    },
    Card {
        title: "Composing",
        settings: &[setting("send-delay", "10", "Undo send delay", "", DELAYS)],
    },
];

//! What can be set, in the domain `chat`. `byo-messages` does what they say.

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "chat";

pub static CARDS: [Card; 2] = [
    Card {
        title: "Privacy",
        settings: &[
            setting(
                "receipts",
                "true",
                "Send read receipts",
                "If this is off, you don’t see those of others",
                Control::Switch,
            ),
            setting(
                "writing",
                "true",
                "Show others when you are writing",
                "If this is off, you don’t see when others are",
                Control::Switch,
            ),
        ],
    },
    Card {
        title: "",
        settings: &[
            setting("notify", "true", "Show notifications", "", Control::Switch),
            setting(
                "download",
                "true",
                "Save pictures automatically",
                "Up to 20 MB each",
                Control::Switch,
            ),
        ],
    },
];

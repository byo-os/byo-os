//! What can be set, in the domain `chat`. `byo-messages` does what they say.

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

pub const DOMAIN: &str = "chat";

pub static CARDS: [Card; 2] = [
    Card {
        title: tr_later!("Privacy"),
        settings: &[
            setting(
                "receipts",
                "true",
                tr_later!("Send read receipts"),
                tr_later!("If this is off, you don’t see those of others"),
                Control::Switch,
            ),
            setting(
                "writing",
                "true",
                tr_later!("Show others when you are writing"),
                tr_later!("If this is off, you don’t see when others are"),
                Control::Switch,
            ),
        ],
    },
    Card {
        title: "",
        settings: &[
            setting(
                "notify",
                "true",
                tr_later!("Show notifications"),
                "",
                Control::Switch,
            ),
            setting(
                "download",
                "true",
                tr_later!("Save pictures automatically"),
                tr_later!("Up to 20 MB each"),
                Control::Switch,
            ),
        ],
    },
];

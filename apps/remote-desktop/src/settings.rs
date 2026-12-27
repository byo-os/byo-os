//! What the window with the settings has.

use byo_kit::settings::{Card, Control, setting};

/// `byo-remote-host` has `share` as well.
pub const DOMAIN: &str = "remote-desktop";

pub static CARDS: [Card; 2] = [
    Card {
        title: "",
        settings: &[
            setting(
                "clipboard",
                "true",
                "Share the clipboard",
                "Text and images that you copy can be pasted on the other computer while you use its screen, and the other way around",
                Control::Switch,
            ),
            setting(
                "screens",
                "true",
                "Show the last screen in the list",
                "Saves a small picture of each screen on this computer",
                Control::Switch,
            ),
        ],
    },
    Card {
        title: "This computer",
        settings: &[setting(
            "share",
            "ask",
            "When another computer requests this screen",
            "Only people who can log in to this computer over SSH can send requests",
            Control::Select(&[("ask", "Ask"), ("never", "Decline")]),
        )],
    },
];

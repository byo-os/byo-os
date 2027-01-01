//! What the window with the settings has.

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

/// `byo-remote-host` has `share` as well.
pub const DOMAIN: &str = "remote-desktop";

pub static CARDS: [Card; 2] = [
    Card {
        title: "",
        settings: &[
            setting(
                "clipboard",
                "true",
                tr_later!("Share the clipboard"),
                tr_later!(
                    "Text and images that you copy can be pasted on the other computer while you use its screen, and the other way around"
                ),
                Control::Switch,
            ),
            setting(
                "screens",
                "true",
                tr_later!("Show the last screen in the list"),
                tr_later!("Saves a small picture of each screen on this computer"),
                Control::Switch,
            ),
        ],
    },
    Card {
        title: tr_later!("This computer"),
        settings: &[setting(
            "share",
            "ask",
            tr_later!("When another computer requests this screen"),
            tr_later!("Only people who can log in to this computer over SSH can send requests"),
            // Translators: An option in the settings: ask each time
            Control::Select(&[("ask", tr_later!("Ask")), ("never", tr_later!("Decline"))]),
        )],
    },
];

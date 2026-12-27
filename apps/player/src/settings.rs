//! What can be set, in the domain `player`

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "player";

pub static CARDS: [Card; 1] = [Card {
    title: "",
    settings: &[
        setting(
            "play-next",
            "true",
            "Play the next file automatically",
            "",
            Control::Switch,
        ),
        setting(
            "fit-window",
            "true",
            "Resize the window to fit the video",
            "",
            Control::Switch,
        ),
    ],
}];

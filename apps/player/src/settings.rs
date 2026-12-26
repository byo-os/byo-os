//! What can be set, in the domain `player`

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "player";

pub static CARDS: [Card; 1] = [Card {
    title: "",
    settings: &[
        setting(
            "play-next",
            "true",
            "Go on with the next file",
            "",
            Control::Switch,
        ),
        setting(
            "fit-window",
            "true",
            "Make the window as large as the video",
            "",
            Control::Switch,
        ),
    ],
}];

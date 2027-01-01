//! What can be set, in the domain `player`

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

pub const DOMAIN: &str = "player";

pub static CARDS: [Card; 1] = [Card {
    title: "",
    settings: &[
        setting(
            "play-next",
            "true",
            tr_later!("Play the next file automatically"),
            "",
            Control::Switch,
        ),
        setting(
            "fit-window",
            "true",
            tr_later!("Resize the window to fit the video"),
            "",
            Control::Switch,
        ),
    ],
}];

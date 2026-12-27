//! What the window with the settings has, and what is remembered.

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "mixer";

pub static CARDS: [Card; 1] = [Card {
    title: "",
    settings: &[
        setting("levels", "true", "Show levels", "", Control::Switch),
        setting(
            "input-level",
            "false",
            "Show the input level",
            "Turns on the microphone while Audio Mixer is open",
            Control::Switch,
        ),
        setting("mode", "mixer", "", "", Control::Hidden),
        setting("channels", "false", "", "", Control::Hidden),
    ],
}];

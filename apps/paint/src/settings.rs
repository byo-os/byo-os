//! What can be set, in the domain `paint`. Files that were open last are there, too, but that isn't something to set.

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

const QUALITIES: &[(&str, &str)] = &[
    ("75", tr_later!("quality", "Medium")),
    ("90", tr_later!("quality", "High")),
    // Translators: The best quality of a saved image
    ("100", tr_later!("Maximum")),
];

pub static CARDS: [Card; 2] = [
    Card {
        // Translators: The activity, not a picture
        title: tr_later!("Drawing"),
        settings: &[
            setting(
                "smooth",
                "true",
                tr_later!("Smooth edges"),
                tr_later!("When off, each pixel has exactly the color you chose"),
                Control::Switch,
            ),
            setting(
                "grid",
                "false",
                tr_later!("Show pixel grid"),
                tr_later!("At 600% and above"),
                Control::Switch,
            ),
        ],
    },
    Card {
        // Translators: A heading above settings for how images are saved
        title: tr_later!("Saving"),
        settings: &[setting(
            "jpeg-quality",
            "90",
            tr_later!("JPEG quality"),
            "",
            Control::Select(QUALITIES),
        )],
    },
];

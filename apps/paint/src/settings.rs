//! What can be set, in the domain `paint`. Files that were open last are there, too, but that isn't something to set.

use byo_kit::settings::{Card, Control, setting};

const QUALITIES: &[(&str, &str)] = &[("75", "Medium"), ("90", "High"), ("100", "Maximum")];

pub static CARDS: [Card; 2] = [
    Card {
        title: "Drawing",
        settings: &[
            setting(
                "smooth",
                "true",
                "Smooth edges",
                "When off, each pixel has exactly the color you chose",
                Control::Switch,
            ),
            setting(
                "grid",
                "false",
                "Show pixel grid",
                "At 600% and above",
                Control::Switch,
            ),
        ],
    },
    Card {
        title: "Saving",
        settings: &[setting(
            "jpeg-quality",
            "90",
            "JPEG quality",
            "",
            Control::Select(QUALITIES),
        )],
    },
];

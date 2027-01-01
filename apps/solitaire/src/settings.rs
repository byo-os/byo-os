//! What the window with the settings has, apart from the backs of the cards. What it means is in `options.rs`.

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

pub static CARDS: [Card; 2] = [
    Card {
        title: tr_later!("Starting with the next game"),
        settings: &[
            setting(
                "draw",
                "3",
                tr_later!("Draw from stock"),
                "",
                Control::Select(&[
                    ("1", tr_later!("One card")),
                    ("3", tr_later!("Three cards")),
                ]),
            ),
            setting(
                "scoring",
                "standard",
                tr_later!("Scoring"),
                "",
                Control::Select(&[
                    // Translators: The ordinary way to count points, next to “Vegas”
                    ("standard", tr_later!("scoring", "Standard")),
                    ("vegas", tr_later!("Vegas")),
                    ("none", tr_later!("None")),
                ]),
            ),
            setting(
                "timed",
                "true",
                tr_later!("Timed game"),
                "",
                Control::Switch,
            ),
        ],
    },
    Card {
        title: "",
        settings: &[
            setting(
                "cumulative",
                "false",
                tr_later!("Cumulative Vegas score"),
                tr_later!("Carries over from game to game"),
                Control::Switch,
            ),
            setting(
                "turn",
                "true",
                tr_later!("Turn over cards automatically"),
                tr_later!("When they’re uncovered"),
                Control::Switch,
            ),
            setting(
                "status-bar",
                "true",
                tr_later!("Show the status bar"),
                "",
                Control::Switch,
            ),
            setting(
                "outline",
                "false",
                tr_later!("Outline dragging"),
                "",
                Control::Switch,
            ),
        ],
    },
];

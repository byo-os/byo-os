//! What the window with the settings has, apart from the backs of the cards. What it means is in `options.rs`.

use byo_kit::settings::{Card, Control, setting};

pub static CARDS: [Card; 2] = [
    Card {
        title: "Starting with the next game",
        settings: &[
            setting(
                "draw",
                "3",
                "Draw from stock",
                "",
                Control::Select(&[("1", "One card"), ("3", "Three cards")]),
            ),
            setting(
                "scoring",
                "standard",
                "Scoring",
                "",
                Control::Select(&[
                    ("standard", "Standard"),
                    ("vegas", "Vegas"),
                    ("none", "None"),
                ]),
            ),
            setting("timed", "true", "Timed game", "", Control::Switch),
        ],
    },
    Card {
        title: "",
        settings: &[
            setting(
                "cumulative",
                "false",
                "Cumulative Vegas score",
                "Carries over from game to game",
                Control::Switch,
            ),
            setting(
                "turn",
                "true",
                "Turn over cards automatically",
                "When they’re uncovered",
                Control::Switch,
            ),
            setting(
                "status-bar",
                "true",
                "Show the status bar",
                "",
                Control::Switch,
            ),
            setting("outline", "false", "Outline dragging", "", Control::Switch),
        ],
    },
];

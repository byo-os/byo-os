//! What the window with the settings has, apart from the backs of the cards. What it means is in `options.rs`.

use byo_kit::settings::{Card, Control, setting};

pub static CARDS: [Card; 2] = [
    Card {
        title: "From the next game on",
        settings: &[
            setting(
                "draw",
                "3",
                "From the stock",
                "",
                Control::Select(&[("1", "Draw one"), ("3", "Draw three")]),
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
                "Keep the score of Vegas",
                "It goes on from game to game",
                Control::Switch,
            ),
            setting(
                "turn",
                "true",
                "Turn cards over by themselves",
                "Once nothing covers them",
                Control::Switch,
            ),
            setting("status-bar", "true", "Status bar", "", Control::Switch),
            setting(
                "outline",
                "false",
                "Drag outlines only",
                "",
                Control::Switch,
            ),
        ],
    },
];

//! What people set in a window, in the domain `maps`. The servers are only in `MAPS.md`, as few have
//! another one.

use byo_kit::settings::{Card, Control, setting};

use crate::consent::ASK;

const DARK: Control = Control::Select(&[
    ("auto", "If windows are"),
    ("always", "Always"),
    ("never", "Never"),
]);

const UNITS: Control = Control::Select(&[("metric", "Kilometers"), ("imperial", "Miles")]);

const WHEEL: Control = Control::Select(&[("move", "Moves the map"), ("zoom", "Zooms")]);

const SIZES: Control = Control::Select(&[
    ("100", "100 MB"),
    ("500", "500 MB"),
    ("1000", "1 GB"),
    ("5000", "5 GB"),
]);

/// The other choice is the name of the server, which isn't always the same.
const ONLINE: Control = Control::Select(&[(ASK, "Ask first")]);

pub static CARDS: [Card; 2] = [
    Card {
        title: "",
        settings: &[
            setting("units", "metric", "Distances", "", UNITS),
            setting("dark-map", "auto", "Dark map", "", DARK),
            setting(
                "wheel",
                "move",
                "Mouse wheel",
                "With Ctrl, it always zooms",
                WHEEL,
            ),
            setting(
                "cache-size",
                "500",
                "Keep on the disk",
                "What was seen loads faster then",
                SIZES,
            ),
        ],
    },
    Card {
        title: "Privacy",
        settings: &[
            setting(
                "search-allowed",
                ASK,
                "Searching online",
                "Sends what you look for to a server",
                ONLINE,
            ),
            setting(
                "routes-allowed",
                ASK,
                "Directions online",
                "Sends the exact places to a server",
                ONLINE,
            ),
        ],
    },
];

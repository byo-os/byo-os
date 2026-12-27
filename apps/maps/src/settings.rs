//! What people set in a window, in the domain `maps`. The servers are only in `MAPS.md`, as few have
//! another one.

use byo_kit::settings::{Card, Control, setting};

use crate::consent::ASK;

const DARK: Control =
    Control::Select(&[("auto", "Auto"), ("always", "Always"), ("never", "Never")]);

const UNITS: Control = Control::Select(&[("metric", "Kilometers"), ("imperial", "Miles")]);

const WHEEL: Control = Control::Select(&[("move", "Move the map"), ("zoom", "Zoom")]);

const SIZES: Control = Control::Select(&[
    ("100", "100 MB"),
    ("500", "500 MB"),
    ("1000", "1 GB"),
    ("5000", "5 GB"),
]);

const STYLES: Control = Control::Select(&[
    ("standard", "Standard"),
    ("quiet", "Quiet"),
    ("classic", "Classic"),
]);

const POINTS: Control = Control::Select(&[("none", "None"), ("few", "Few"), ("all", "All")]);

/// The other choice is the name of the server, which isn't always the same.
const ONLINE: Control = Control::Select(&[(ASK, "Ask first")]);

pub static CARDS: [Card; 3] = [
    Card {
        title: "Map",
        settings: &[
            setting(
                "style",
                "standard",
                "Map style",
                "OpenFreeMap can see which places you view. With Classic, the OpenStreetMap Foundation can",
                STYLES,
            ),
            setting("dark-map", "auto", "Dark map", "", DARK),
            setting(
                "points",
                "few",
                "Points of interest",
                "“Few” shows stations, hospitals and attractions",
                POINTS,
            ),
            setting("buildings", "true", "Buildings", "", Control::Switch),
            setting(
                "buildings-3d",
                "true",
                "3D buildings",
                "Shown when zoomed in",
                Control::Switch,
            ),
            setting("labels", "true", "Labels", "", Control::Switch),
        ],
    },
    Card {
        title: "",
        settings: &[
            setting("units", "metric", "Distances", "", UNITS),
            setting(
                "wheel",
                "move",
                "Scroll wheel",
                "Scrolling with Ctrl always zooms",
                WHEEL,
            ),
            setting(
                "cache-size",
                "500",
                "Cache size",
                "Places you viewed before load faster",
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
                "Online search",
                "Sends your searches to a server",
                ONLINE,
            ),
            setting(
                "routes-allowed",
                ASK,
                "Online directions",
                "Sends exact locations to a server",
                ONLINE,
            ),
        ],
    },
];

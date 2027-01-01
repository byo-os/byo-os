//! What people set in a window, in the domain `maps`. The servers are only in `MAPS.md`, as few have
//! another one.

use byo_kit::settings::{Card, Control, setting};
use byo_kit::{tr_later, trc_later};

use crate::consent::ASK;

const DARK: Control = Control::Select(&[
    ("auto", tr_later!("Auto")),
    ("always", tr_later!("Always")),
    ("never", tr_later!("Never")),
]);

const UNITS: Control = Control::Select(&[
    ("metric", tr_later!("Kilometers")),
    ("imperial", tr_later!("Miles")),
]);

const WHEEL: Control = Control::Select(&[
    ("move", tr_later!("Move the map")),
    // Translators: What the mouse wheel does: “Move the map” or “Zoom”
    ("zoom", tr_later!("button", "Zoom")),
]);

const SIZES: Control = Control::Select(&[
    ("100", "100 MB"),
    ("500", "500 MB"),
    ("1000", "1 GB"),
    ("5000", "5 GB"),
]);

const STYLES: Control = Control::Select(&[
    // Translators: The ordinary look of the map, next to “Quiet”
    ("standard", tr_later!("map", "Standard")),
    ("quiet", trc_later!("map", "Quiet")),
    // Translators: A style of the map
    ("classic", tr_later!("Classic")),
]);

const POINTS: Control = Control::Select(&[
    ("none", tr_later!("None")),
    ("few", tr_later!("Few")),
    ("all", tr_later!("All")),
]);

/// The other choice is the name of the server, which isn't always the same.
const ONLINE: Control = Control::Select(&[(ASK, tr_later!("Ask first"))]);

pub static CARDS: [Card; 3] = [
    Card {
        title: tr_later!("Map"),
        settings: &[
            setting(
                "style",
                "standard",
                tr_later!("Map style"),
                tr_later!(
                    "OpenFreeMap can see which places you view. With Classic, the OpenStreetMap Foundation can see them."
                ),
                STYLES,
            ),
            setting("dark-map", "auto", tr_later!("Dark map"), "", DARK),
            setting(
                "points",
                "few",
                tr_later!("Points of interest"),
                tr_later!("“Few” shows stations, hospitals and attractions"),
                POINTS,
            ),
            setting(
                "buildings",
                "true",
                tr_later!("Buildings"),
                "",
                Control::Switch,
            ),
            setting(
                "buildings-3d",
                "true",
                "3D buildings",
                tr_later!("Shown when zoomed in"),
                Control::Switch,
            ),
            // Translators: Names of places on the map
            setting("labels", "true", tr_later!("Labels"), "", Control::Switch),
        ],
    },
    Card {
        title: "",
        settings: &[
            setting("units", "metric", tr_later!("Distances"), "", UNITS),
            setting(
                "wheel",
                "move",
                tr_later!("Scroll wheel"),
                tr_later!("Scrolling with Ctrl always zooms"),
                WHEEL,
            ),
            setting(
                "cache-size",
                "500",
                tr_later!("Cache size"),
                tr_later!("Places you viewed before load faster"),
                SIZES,
            ),
        ],
    },
    Card {
        title: tr_later!("Privacy"),
        settings: &[
            setting(
                "search-allowed",
                ASK,
                tr_later!("Online search"),
                tr_later!("Sends your searches to a server"),
                ONLINE,
            ),
            setting(
                "routes-allowed",
                ASK,
                tr_later!("Online directions"),
                tr_later!("Sends exact locations to a server"),
                ONLINE,
            ),
        ],
    },
];

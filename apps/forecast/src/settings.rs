//! What can be set, in the domain `weather`. `WEATHER.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "weather";

/// What a permission is if nobody has given it
const ASK: &str = "ask";

const TEMPERATURES: Control = Control::Select(&[
    ("auto", "As usual here"),
    ("c", "Celsius"),
    ("f", "Fahrenheit"),
]);

const WINDS: Control = Control::Select(&[
    ("auto", "As usual here"),
    ("kmh", "km/h"),
    ("mph", "mph"),
    ("ms", "m/s"),
    ("kn", "Knots"),
]);

const PROVIDERS: Control = Control::Select(&[("met-norway", "MET Norway")]);

/// The other choice is the name of the server, which isn't always the same.
const ONLINE: Control = Control::Select(&[(ASK, "Ask first")]);

pub static CARDS: [Card; 3] = [
    Card {
        title: "Units",
        settings: &[
            setting("temperature", "auto", "Temperature", "", TEMPERATURES),
            setting("wind", "auto", "Wind", "", WINDS),
        ],
    },
    Card {
        title: "",
        settings: &[
            // The menu bar has this one.
            setting(
                "weather",
                "true",
                "Show in the menu bar",
                "Once there is a place",
                Control::Switch,
            )
            .of("panel"),
            setting("provider", "met-norway", "Forecasts from", "", PROVIDERS),
        ],
    },
    Card {
        title: "Privacy",
        settings: &[
            setting(
                "forecast-allowed",
                ASK,
                "Getting forecasts",
                "Sends roughly where your places are to a server",
                ONLINE,
            ),
            setting(
                "search-allowed",
                ASK,
                "Searching for places",
                "Sends what you look for to a server",
                ONLINE,
            ),
        ],
    },
];

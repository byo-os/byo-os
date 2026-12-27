//! What can be set, in the domain `weather`. `WEATHER.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "weather";

/// What a permission is if nobody has given it
const ASK: &str = "ask";

const TEMPERATURES: Control =
    Control::Select(&[("auto", "Automatic"), ("c", "Celsius"), ("f", "Fahrenheit")]);

const WINDS: Control = Control::Select(&[
    ("auto", "Automatic"),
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
                "Show weather in the menu bar",
                "After you’ve added a place",
                Control::Switch,
            )
            .of("panel"),
            setting("provider", "met-norway", "Forecast provider", "", PROVIDERS),
        ],
    },
    Card {
        title: "Privacy",
        settings: &[
            setting(
                "forecast-allowed",
                ASK,
                "Get forecasts online",
                "Sends the approximate location of your places to a server",
                ONLINE,
            ),
            setting(
                "search-allowed",
                ASK,
                "Search for places online",
                "Sends your search text to a server",
                ONLINE,
            ),
        ],
    },
];

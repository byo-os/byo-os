//! What can be set, in the domain `weather`. `WEATHER.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

pub const DOMAIN: &str = "weather";

/// What a permission is if nobody has given it
const ASK: &str = "ask";

const TEMPERATURES: Control = Control::Select(&[
    ("auto", tr_later!("Automatic")),
    ("c", tr_later!("Celsius")),
    ("f", tr_later!("Fahrenheit")),
]);

const WINDS: Control = Control::Select(&[
    ("auto", tr_later!("Automatic")),
    ("kmh", "km/h"),
    ("mph", "mph"),
    ("ms", "m/s"),
    // Translators: The unit of speed, for wind
    ("kn", tr_later!("Knots")),
]);

const PROVIDERS: Control = Control::Select(&[("met-norway", "MET Norway")]);

/// The other choice is the name of the server, which isn't always the same.
const ONLINE: Control = Control::Select(&[(ASK, tr_later!("Ask first"))]);

pub static CARDS: [Card; 3] = [
    Card {
        title: tr_later!("Units"),
        settings: &[
            setting(
                "temperature",
                "auto",
                tr_later!("weather", "Temperature"),
                "",
                TEMPERATURES,
            ),
            setting("wind", "auto", tr_later!("Wind"), "", WINDS),
        ],
    },
    Card {
        title: "",
        settings: &[
            // The menu bar has this one.
            setting(
                "weather",
                "true",
                tr_later!("Show weather in the menu bar"),
                tr_later!("After you’ve added a place"),
                Control::Switch,
            )
            .of("panel"),
            setting(
                "provider",
                "met-norway",
                tr_later!("Forecast provider"),
                "",
                PROVIDERS,
            ),
        ],
    },
    Card {
        title: tr_later!("Privacy"),
        settings: &[
            setting(
                "forecast-allowed",
                ASK,
                tr_later!("Get forecasts online"),
                tr_later!("Sends the approximate location of your places to a server"),
                ONLINE,
            ),
            setting(
                "search-allowed",
                ASK,
                tr_later!("Search for places online"),
                tr_later!("Sends your search text to a server"),
                ONLINE,
            ),
        ],
    },
];

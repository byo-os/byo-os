//! What can be set, in the domain `stocks`. `STOCKS.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "stocks";

/// What a permission is if nobody has given it
const ASK: &str = "ask";

/// Both CoinGecko and the European Central Bank have these.
const CURRENCIES: Control = Control::Select(&[
    ("usd", "US dollar"),
    ("eur", "Euro"),
    ("gbp", "British pound"),
    ("jpy", "Japanese yen"),
    ("chf", "Swiss franc"),
    ("aud", "Australian dollar"),
    ("brl", "Brazilian real"),
    ("cad", "Canadian dollar"),
    ("cny", "Chinese yuan"),
    ("czk", "Czech koruna"),
    ("dkk", "Danish krone"),
    ("inr", "Indian rupee"),
    ("krw", "South Korean won"),
    ("mxn", "Mexican peso"),
    ("nok", "Norwegian krone"),
    ("pln", "Polish złoty"),
    ("sek", "Swedish krona"),
]);

/// It is different in East Asia.
const GAINS: Control = Control::Select(&[("green", "Green"), ("red", "Red")]);

/// The other choice is the name of the server.
const ONLINE: Control = Control::Select(&[(ASK, "Ask first")]);

pub static CARDS: [Card; 2] = [
    Card {
        title: "",
        settings: &[
            setting(
                "currency",
                "usd",
                "Currency",
                "For crypto and exchange rates",
                CURRENCIES,
            ),
            setting("gains", "green", "Color for gains", "", GAINS),
            // The last one that was chosen for a chart
            setting("range", "month", "", "", Control::Hidden),
        ],
    },
    Card {
        title: "Privacy",
        settings: &[
            setting(
                "alpha-vantage-allowed",
                ASK,
                "Get share prices online",
                "Sends the symbols you follow to Alpha Vantage",
                ONLINE,
            ),
            setting(
                "ecb-allowed",
                ASK,
                "Get exchange rates online",
                "Doesn’t send which currencies you follow",
                ONLINE,
            ),
            setting(
                "coingecko-allowed",
                ASK,
                "Get crypto prices online",
                "Sends the coins you follow to CoinGecko",
                ONLINE,
            ),
        ],
    },
];

/// The setting that says whether a source may be asked, by its name
pub fn allowed(source: &str) -> &'static str {
    match source {
        "alpha-vantage" => "alpha-vantage-allowed",
        "ecb" => "ecb-allowed",
        _ => "coingecko-allowed",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources;

    #[test]
    fn all_sources_have_one() {
        for source in sources::all() {
            assert_eq!(allowed(source.name()), format!("{}-allowed", source.name()));
        }
    }
}

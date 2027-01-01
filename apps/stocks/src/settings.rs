//! What can be set, in the domain `stocks`. `STOCKS.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

pub const DOMAIN: &str = "stocks";

/// What a permission is if nobody has given it
const ASK: &str = "ask";

/// Both CoinGecko and the European Central Bank have these.
const CURRENCIES: Control = Control::Select(&[
    ("usd", tr_later!("US dollar")),
    ("eur", tr_later!("Euro")),
    ("gbp", tr_later!("British pound")),
    ("jpy", tr_later!("Japanese yen")),
    ("chf", tr_later!("Swiss franc")),
    ("aud", tr_later!("Australian dollar")),
    ("brl", tr_later!("Brazilian real")),
    ("cad", tr_later!("Canadian dollar")),
    ("cny", tr_later!("Chinese yuan")),
    ("czk", tr_later!("Czech koruna")),
    ("dkk", tr_later!("Danish krone")),
    ("inr", tr_later!("Indian rupee")),
    ("krw", tr_later!("South Korean won")),
    ("mxn", tr_later!("Mexican peso")),
    ("nok", tr_later!("Norwegian krone")),
    ("pln", tr_later!("Polish złoty")),
    ("sek", tr_later!("Swedish krona")),
]);

/// It is different in East Asia.
const GAINS: Control = Control::Select(&[("green", tr_later!("Green")), ("red", tr_later!("Red"))]);

/// The other choice is the name of the server.
const ONLINE: Control = Control::Select(&[(ASK, tr_later!("Ask first"))]);

pub static CARDS: [Card; 2] = [
    Card {
        title: "",
        settings: &[
            setting(
                "currency",
                "usd",
                tr_later!("Currency"),
                tr_later!("For crypto and exchange rates"),
                CURRENCIES,
            ),
            setting("gains", "green", tr_later!("Color for gains"), "", GAINS),
            // The last one that was chosen for a chart
            setting("range", "month", "", "", Control::Hidden),
        ],
    },
    Card {
        title: tr_later!("Privacy"),
        settings: &[
            setting(
                "alpha-vantage-allowed",
                ASK,
                tr_later!("Get share prices online"),
                tr_later!("Sends the symbols you follow to Alpha Vantage"),
                ONLINE,
            ),
            setting(
                "ecb-allowed",
                ASK,
                tr_later!("Get exchange rates online"),
                tr_later!("Doesn’t send which currencies you follow"),
                ONLINE,
            ),
            setting(
                "coingecko-allowed",
                ASK,
                tr_later!("Get crypto prices online"),
                tr_later!("Sends the coins you follow to CoinGecko"),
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

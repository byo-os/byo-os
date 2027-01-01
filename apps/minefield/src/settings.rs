//! What can be set, in the domain `minefield`

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

pub const DOMAIN: &str = "minefield";

pub static CARDS: [Card; 1] = [Card {
    title: "",
    settings: &[
        setting(
            "marks",
            "true",
            tr_later!("Question marks"),
            tr_later!("For cells you aren’t sure about"),
            Control::Switch,
        ),
        setting("color", "true", tr_later!("Color"), "", Control::Switch),
    ],
}];

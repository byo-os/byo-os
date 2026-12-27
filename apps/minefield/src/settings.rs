//! What can be set, in the domain `minefield`

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "minefield";

pub static CARDS: [Card; 1] = [Card {
    title: "",
    settings: &[
        setting(
            "marks",
            "true",
            "Question marks",
            "For cells you aren’t sure about",
            Control::Switch,
        ),
        setting("color", "true", "Color", "", Control::Switch),
    ],
}];

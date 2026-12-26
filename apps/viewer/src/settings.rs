//! What can be set, in the domain `viewer`

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "viewer";

const ZOOM: Control = Control::Select(&[("fit", "In the window"), ("actual", "Actual size")]);

pub static CARDS: [Card; 1] = [Card {
    title: "",
    settings: &[
        setting("zoom", "fit", "Show files", "", ZOOM),
        setting(
            "pages",
            "true",
            "Show the pages of documents at the side",
            "",
            Control::Switch,
        ),
    ],
}];

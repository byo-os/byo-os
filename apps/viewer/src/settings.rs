//! What can be set, in the domain `viewer`

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "viewer";

const ZOOM: Control = Control::Select(&[("fit", "Zoom to fit"), ("actual", "Actual size")]);

pub static CARDS: [Card; 1] = [Card {
    title: "",
    settings: &[
        setting("zoom", "fit", "Default zoom", "", ZOOM),
        setting(
            "pages",
            "true",
            "Show document pages in the sidebar",
            "",
            Control::Switch,
        ),
        setting(
            "checks",
            "true",
            "Show a grid behind transparent images",
            "",
            Control::Switch,
        ),
    ],
}];

//! What can be set, in the domain `viewer`

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

pub const DOMAIN: &str = "viewer";

const ZOOM: Control = Control::Select(&[
    ("fit", tr_later!("Zoom to fit")),
    ("actual", tr_later!("Actual size")),
]);

pub static CARDS: [Card; 1] = [Card {
    title: "",
    settings: &[
        setting("zoom", "fit", tr_later!("Default zoom"), "", ZOOM),
        setting(
            "pages",
            "true",
            tr_later!("Show document pages in the sidebar"),
            "",
            Control::Switch,
        ),
        setting(
            "checks",
            "true",
            tr_later!("Show a grid behind transparent images"),
            "",
            Control::Switch,
        ),
    ],
}];

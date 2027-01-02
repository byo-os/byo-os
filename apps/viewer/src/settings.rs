//! What can be set, in the domain `viewer`

use byo_kit::settings::{Card, Control, setting};
use byo_kit::{tr_later, turning};

pub const DOMAIN: &str = "viewer";

const ZOOM: Control = Control::Select(&[
    ("fit", tr_later!("Zoom to fit")),
    ("actual", tr_later!("Actual size")),
]);

/// How the pages of documents are shown, see [`crate::book::Layout`]
pub const LAYOUTS: [(&str, &str); 3] = [
    ("scroll", tr_later!("Continuous Scroll")),
    ("pages", tr_later!("Single Page")),
    // Translators: Two pages of a book next to each other
    ("spread", tr_later!("Two Pages")),
];

pub static CARDS: [Card; 1] = [Card {
    title: "",
    settings: &[
        setting("zoom", "fit", tr_later!("Default zoom"), "", ZOOM),
        setting(
            "layout",
            "scroll",
            tr_later!("Show documents as"),
            "",
            Control::Select(&LAYOUTS),
        ),
        setting(
            "turn",
            "curl",
            tr_later!("Page turning"),
            tr_later!("For documents that are shown as single pages or two pages"),
            Control::Select(&turning::CHOICES),
        ),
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

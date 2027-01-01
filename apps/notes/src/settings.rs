//! What can be set, in the domain `notes`

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

pub const DOMAIN: &str = "notes";

const SORTS: Control = Control::Select(&[
    ("changed", tr_later!("Date edited")),
    ("title", tr_later!("Title")),
]);

/// The folders are only known later.
const FOLDERS: Control = Control::Select(&[("", tr_later!("Notes"))]);

/// What `.format` calls them
const STYLES: Control = Control::Select(&[
    // Translators: The style of ordinary text, as opposed to headings
    ("plain", tr_later!("Body")),
    // Translators: A paragraph style for the largest heading
    ("heading-1", tr_later!("heading", "Title")),
    ("heading-2", tr_later!("Heading")),
]);

pub static CARDS: [Card; 2] = [
    Card {
        title: "",
        settings: &[setting("sort", "changed", tr_later!("Sort by"), "", SORTS)],
    },
    Card {
        title: tr_later!("New notes"),
        settings: &[
            setting(
                "folder",
                "",
                tr_later!("Default folder"),
                tr_later!("If no folder is selected"),
                FOLDERS,
            ),
            setting("begin-with", "plain", tr_later!("Start with"), "", STYLES),
        ],
    },
];

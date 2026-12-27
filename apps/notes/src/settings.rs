//! What can be set, in the domain `notes`

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "notes";

const SORTS: Control = Control::Select(&[("changed", "Date edited"), ("title", "Title")]);

/// The folders are only known later.
const FOLDERS: Control = Control::Select(&[("", "Notes")]);

/// What `.format` calls them
const STYLES: Control = Control::Select(&[
    ("plain", "Body"),
    ("heading-1", "Title"),
    ("heading-2", "Heading"),
]);

pub static CARDS: [Card; 2] = [
    Card {
        title: "",
        settings: &[setting("sort", "changed", "Sort by", "", SORTS)],
    },
    Card {
        title: "New notes",
        settings: &[
            setting(
                "folder",
                "",
                "Default folder",
                "If no folder is selected",
                FOLDERS,
            ),
            setting("begin-with", "plain", "Start with", "", STYLES),
        ],
    },
];

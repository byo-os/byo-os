//! What can be set, in the domain `notes`

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "notes";

const SORTS: Control = Control::Select(&[("changed", "Last changed first"), ("title", "By title")]);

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
        settings: &[setting("sort", "changed", "Sort notes", "", SORTS)],
    },
    Card {
        title: "New notes",
        settings: &[
            setting(
                "folder",
                "",
                "Put them into",
                "If no other folder is open",
                FOLDERS,
            ),
            setting("begin-with", "plain", "Begin with", "", STYLES),
        ],
    },
];

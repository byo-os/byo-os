//! What can be set, in the domain `files`, which `byo-files` reads as well. How folders look isn't
//! here, as that is always what it was in the last window.

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "files";

const ARCHIVES: Control = Control::Select(&[
    ("extract", "Extracts them"),
    ("browse", "Shows what is in them"),
]);

pub static CARDS: [Card; 1] = [Card {
    title: "",
    settings: &[
        setting(
            "start-folder",
            "",
            "Start in",
            "",
            Control::Folder("Your home folder"),
        ),
        setting("open-archives", "extract", "Opening archives", "", ARCHIVES),
    ],
}];

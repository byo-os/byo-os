//! What can be set, in the domain `photos`. `PHOTOS.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "photos";

const ORDER: Control = Control::Select(&[("new", "Newest first"), ("old", "Oldest first")]);

const SECONDS: Control = Control::Select(&[
    ("3", "3 seconds"),
    ("5", "5 seconds"),
    ("10", "10 seconds"),
    ("30", "30 seconds"),
]);

const FOLDERS: Control = Control::Select(&[
    ("day", "By day"),
    ("month", "By month"),
    ("none", "No subfolders"),
]);

pub static CARDS: [Card; 1] = [Card {
    title: "",
    settings: &[
        setting("order", "new", "Sort photos", "", ORDER),
        setting("slideshow", "5", "Show each slide for", "", SECONDS),
        setting(
            "import-folders",
            "day",
            "Organize imported photos",
            "",
            FOLDERS,
        ),
        // These are in a list of their own.
        setting("folders", "", "Folders", "", Control::Hidden),
    ],
}];

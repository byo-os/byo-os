//! What can be set, in the domain `files`, which `byo-files` reads as well. How folders look isn't
//! here, as that is always what it was in the last window.

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "files";

const ARCHIVES: Control =
    Control::Select(&[("extract", "Extract them"), ("browse", "Show contents")]);

pub static CARDS: [Card; 1] = [Card {
    title: "",
    settings: &[
        setting(
            "start-folder",
            "",
            "New windows open in",
            "",
            Control::Folder("Home folder"),
        ),
        setting(
            "open-archives",
            "extract",
            "When opening archives",
            "",
            ARCHIVES,
        ),
    ],
}];

//! What can be set, in the domain `files`, which `byo-files` reads as well. How folders look isn't
//! here, as that is always what it was in the last window.

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

pub const DOMAIN: &str = "files";

const ARCHIVES: Control = Control::Select(&[
    ("extract", tr_later!("Extract them")),
    ("browse", tr_later!("Show contents")),
]);

pub static CARDS: [Card; 1] = [Card {
    title: "",
    settings: &[
        setting(
            "start-folder",
            "",
            tr_later!("New windows open in"),
            "",
            Control::Folder(tr_later!("Home folder")),
        ),
        setting(
            "open-archives",
            "extract",
            tr_later!("When opening archives"),
            "",
            ARCHIVES,
        ),
    ],
}];

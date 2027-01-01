//! What can be set, in the domain `photos`. `PHOTOS.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

pub const DOMAIN: &str = "photos";

const ORDER: Control = Control::Select(&[
    ("new", tr_later!("Newest first")),
    ("old", tr_later!("Oldest first")),
]);

const SECONDS: Control = Control::Select(&[
    ("3", "3 seconds"),
    ("5", "5 seconds"),
    ("10", "10 seconds"),
    ("30", "30 seconds"),
]);

const FOLDERS: Control = Control::Select(&[
    ("day", tr_later!("By day")),
    ("month", tr_later!("By month")),
    ("none", tr_later!("No subfolders")),
]);

pub static CARDS: [Card; 1] = [Card {
    title: "",
    settings: &[
        setting("order", "new", tr_later!("Sort photos"), "", ORDER),
        setting(
            "slideshow",
            "5",
            tr_later!("Show each slide for"),
            "",
            SECONDS,
        ),
        setting(
            "import-folders",
            "day",
            tr_later!("Organize imported photos"),
            "",
            FOLDERS,
        ),
        // These are in a list of their own.
        setting("folders", "", tr_later!("Folders"), "", Control::Hidden),
    ],
}];

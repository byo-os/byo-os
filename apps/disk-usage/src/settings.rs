//! What people set in a window, in the domain `disk-usage`

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

pub const DOMAIN: &str = "disk-usage";

pub static CARDS: [Card; 1] = [Card {
    title: "",
    settings: &[
        setting(
            "size",
            "disk",
            tr_later!("Sizes"),
            "",
            Control::Select(&[
                ("disk", tr_later!("Size on disk")),
                ("file", tr_later!("File size")),
            ]),
        ),
        setting(
            "other-volumes",
            "false",
            tr_later!("Include other volumes"),
            tr_later!("Applies to the next scan"),
            Control::Switch,
        ),
        // The toolbar and the menu change it.
        setting("view", "both", "", "", Control::Hidden),
    ],
}];

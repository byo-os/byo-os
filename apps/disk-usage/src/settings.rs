//! What people set in a window, in the domain `disk-usage`

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "disk-usage";

pub static CARDS: [Card; 1] = [Card {
    title: "",
    settings: &[
        setting(
            "size",
            "disk",
            "Sizes",
            "",
            Control::Select(&[("disk", "Size on disk"), ("file", "File size")]),
        ),
        setting(
            "other-volumes",
            "false",
            "Include other volumes",
            "Applies to the next scan",
            Control::Switch,
        ),
        // The toolbar and the menu change it.
        setting("view", "both", "", "", Control::Hidden),
    ],
}];

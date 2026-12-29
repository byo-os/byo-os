//! The settings of `byo-backup`. The defaults have to be the same there.

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "backup";

pub static CARDS: [Card; 1] = [Card {
    title: "",
    settings: &[
        setting(
            "automatic",
            "true",
            "Back up automatically",
            "",
            Control::Switch,
        ),
        setting(
            "on-battery",
            "true",
            "Back up on battery power",
            "As long as it’s above 50%",
            Control::Switch,
        ),
        setting(
            "on-metered",
            "false",
            "Use networks that may cost something",
            "",
            Control::Switch,
        ),
        setting(
            "upload-limit",
            "0",
            "Upload speed",
            "",
            Control::Select(&[
                ("0", "Unlimited"),
                ("500", "500 KB/s"),
                ("1000", "1 MB/s"),
                ("2000", "2 MB/s"),
                ("5000", "5 MB/s"),
            ]),
        ),
    ],
}];

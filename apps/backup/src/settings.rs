//! The settings of `byo-backup`. The defaults have to be the same there.

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

pub const DOMAIN: &str = "backup";

pub static CARDS: [Card; 1] = [Card {
    title: "",
    settings: &[
        setting(
            "automatic",
            "true",
            tr_later!("Back up automatically"),
            "",
            Control::Switch,
        ),
        setting(
            "on-battery",
            "true",
            tr_later!("Back up on battery power"),
            tr_later!("As long as it’s above 50%"),
            Control::Switch,
        ),
        setting(
            "on-metered",
            "false",
            tr_later!("Use networks that may cost something"),
            "",
            Control::Switch,
        ),
        setting(
            "upload-limit",
            "0",
            tr_later!("Upload speed"),
            "",
            Control::Select(&[
                // Translators: How fast backups may be uploaded
                ("0", tr_later!("Unlimited")),
                ("500", tr_later!("500 KB/s")),
                ("1000", tr_later!("1 MB/s")),
                ("2000", tr_later!("2 MB/s")),
                ("5000", tr_later!("5 MB/s")),
            ]),
        ),
    ],
}];

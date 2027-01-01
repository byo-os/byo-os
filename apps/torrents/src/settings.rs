//! What the window with the settings has. What it means is in `options.rs`.

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

const SPEEDS: Control = Control::Select(&[
    ("0", tr_later!("No limit")),
    ("100", tr_later!("100 KB/s")),
    ("500", tr_later!("500 KB/s")),
    ("1000", tr_later!("1 MB/s")),
    ("2000", tr_later!("2 MB/s")),
    ("5000", tr_later!("5 MB/s")),
    ("10000", tr_later!("10 MB/s")),
]);

const RATIOS: Control = Control::Select(&[
    ("0", tr_later!("No limit")),
    ("0.5", tr_later!("Half the size")),
    ("1", tr_later!("The same size")),
    ("2", tr_later!("Twice the size")),
    ("5", tr_later!("5 times the size")),
]);

const COUNTS: Control = Control::Select(&[
    ("0", tr_later!("No limit")),
    ("1", "1"),
    ("3", "3"),
    ("5", "5"),
    ("10", "10"),
    ("20", "20"),
]);

pub static CARDS: [Card; 3] = [
    Card {
        title: "",
        settings: &[
            setting(
                "folder",
                "",
                tr_later!("Save to"),
                "",
                Control::Folder(tr_later!("Downloads folder")),
            ),
            setting(
                "notify",
                "true",
                tr_later!("Notify when a download finishes"),
                "",
                Control::Switch,
            ),
        ],
    },
    Card {
        title: tr_later!("Limits"),
        settings: &[
            setting("down", "0", tr_later!("Maximum download speed"), "", SPEEDS),
            setting("up", "0", tr_later!("Maximum upload speed"), "", SPEEDS),
            setting(
                "ratio",
                "2",
                tr_later!("Stop seeding after uploading"),
                tr_later!("Compared to the download size"),
                RATIOS,
            ),
            setting(
                "downloads",
                "5",
                tr_later!("Simultaneous downloads"),
                "",
                COUNTS,
            ),
            setting("seeds", "10", tr_later!("Simultaneous uploads"), "", COUNTS),
        ],
    },
    Card {
        title: tr_later!("Network"),
        settings: &[
            setting(
                "open-port",
                "true",
                tr_later!("Open a port automatically"),
                tr_later!("Asks your router to allow incoming connections for faster transfers"),
                Control::Switch,
            ),
            setting(
                "find-others",
                "true",
                tr_later!("Find peers without trackers"),
                tr_later!("Uses DHT and similar methods. Most magnet links require it."),
                Control::Switch,
            ),
            setting(
                "only-encrypted",
                "false",
                tr_later!("Require encryption"),
                tr_later!(
                    "Helps if your provider slows down BitTorrent. It hides nothing from other peers."
                ),
                Control::Switch,
            ),
        ],
    },
];

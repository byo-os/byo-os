//! What the window with the settings has. What it means is in `options.rs`.

use byo_kit::settings::{Card, Control, setting};

const SPEEDS: Control = Control::Select(&[
    ("0", "No limit"),
    ("100", "100 KB/s"),
    ("500", "500 KB/s"),
    ("1000", "1 MB/s"),
    ("2000", "2 MB/s"),
    ("5000", "5 MB/s"),
    ("10000", "10 MB/s"),
]);

const RATIOS: Control = Control::Select(&[
    ("0", "No limit"),
    ("0.5", "Half the size"),
    ("1", "The same size"),
    ("2", "Twice the size"),
    ("5", "5 times the size"),
]);

const COUNTS: Control = Control::Select(&[
    ("0", "No limit"),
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
                "Save to",
                "",
                Control::Folder("Downloads folder"),
            ),
            setting(
                "notify",
                "true",
                "Notify when a download finishes",
                "",
                Control::Switch,
            ),
        ],
    },
    Card {
        title: "Limits",
        settings: &[
            setting("down", "0", "Maximum download speed", "", SPEEDS),
            setting("up", "0", "Maximum upload speed", "", SPEEDS),
            setting(
                "ratio",
                "2",
                "Stop seeding after uploading",
                "Compared to the download size",
                RATIOS,
            ),
            setting("downloads", "5", "Simultaneous downloads", "", COUNTS),
            setting("seeds", "10", "Simultaneous uploads", "", COUNTS),
        ],
    },
    Card {
        title: "Network",
        settings: &[
            setting(
                "open-port",
                "true",
                "Open a port automatically",
                "Asks your router to allow incoming connections for faster transfers",
                Control::Switch,
            ),
            setting(
                "find-others",
                "true",
                "Find peers without trackers",
                "Uses DHT and similar methods. Most magnet links require it.",
                Control::Switch,
            ),
            setting(
                "only-encrypted",
                "false",
                "Require encryption",
                "Helps if your provider slows down BitTorrent. It hides nothing from other peers.",
                Control::Switch,
            ),
        ],
    },
];

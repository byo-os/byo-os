//! What the window with the settings has. What it means is in `options.rs`.

use byo_kit::settings::{Card, Control, setting};

const SPEEDS: Control = Control::Select(&[
    ("0", "No limit"),
    ("100", "100 kB/s"),
    ("500", "500 kB/s"),
    ("1000", "1 MB/s"),
    ("2000", "2 MB/s"),
    ("5000", "5 MB/s"),
    ("10000", "10 MB/s"),
]);

const RATIOS: Control = Control::Select(&[
    ("0", "No limit"),
    ("0.5", "Half as much"),
    ("1", "As much"),
    ("2", "Twice as much"),
    ("5", "5 times as much"),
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
                "Save in",
                "",
                Control::Folder("Your folder for downloads"),
            ),
            setting(
                "notify",
                "true",
                "Say when something is downloaded",
                "",
                Control::Switch,
            ),
        ],
    },
    Card {
        title: "Limits",
        settings: &[
            setting("down", "0", "Download with at most", "", SPEEDS),
            setting("up", "0", "Share with at most", "", SPEEDS),
            setting(
                "ratio",
                "2",
                "Share until others got",
                "Compared to what was downloaded. It is paused then",
                RATIOS,
            ),
            setting("downloads", "5", "Downloads at once", "", COUNTS),
            setting("seeds", "10", "Shared at once", "", COUNTS),
        ],
    },
    Card {
        title: "Network",
        settings: &[
            setting(
                "open-port",
                "true",
                "Open a port",
                "Asks the router to let others connect, which makes it faster",
                Control::Switch,
            ),
            setting(
                "find-others",
                "true",
                "Find people through others",
                "With DHT and the like, besides trackers. Most links need it",
                Control::Switch,
            ),
            setting(
                "only-encrypted",
                "false",
                "Only encrypted connections",
                "Against providers that slow it down. It hides nothing from others who share it",
                Control::Switch,
            ),
        ],
    },
];

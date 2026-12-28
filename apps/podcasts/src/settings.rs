//! What can be set, in the domain `podcasts`. `PODCASTS.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "podcasts";

/// What a permission is if nobody has given it
const ASK: &str = "ask";

/// The other choice is the name of the server.
const ONLINE: Control = Control::Select(&[(ASK, "Ask first")]);

/// How often to look for new episodes, in minutes
const CHECKS: Control = Control::Select(&[
    ("30", "Every 30 minutes"),
    ("60", "Every hour"),
    ("360", "Every 6 hours"),
    ("1440", "Every day"),
    ("0", "Manually"),
]);

/// How many of the newest episodes of each podcast
const NEWEST: Control = Control::Select(&[
    ("0", "Never"),
    ("1", "Latest episode of each podcast"),
    ("3", "3 latest episodes of each podcast"),
    ("5", "5 latest episodes of each podcast"),
]);

/// In GB
const LIMITS: Control = Control::Select(&[
    ("1", "1 GB"),
    ("2", "2 GB"),
    ("5", "5 GB"),
    ("10", "10 GB"),
    ("20", "20 GB"),
    ("0", "No limit"),
]);

pub static CARDS: [Card; 4] = [
    Card {
        title: "Podcasts",
        settings: &[
            setting("check", "60", "Check for new episodes", "", CHECKS),
            setting(
                "play-next",
                "true",
                "Continue with Up Next",
                "",
                Control::Switch,
            ),
            // These are in the View menu, and next to what plays.
            setting("hide-played", "false", "", "", Control::Hidden),
            setting("speed", "1", "", "", Control::Hidden),
            setting("book-speed", "1", "", "", Control::Hidden),
        ],
    },
    Card {
        title: "Downloads",
        settings: &[
            setting("download", "0", "Download automatically", "", NEWEST),
            setting(
                "remove-played",
                "true",
                "Remove played downloads",
                "",
                Control::Switch,
            ),
            setting(
                "limit",
                "5",
                "Storage limit",
                "Played episodes are removed first",
                LIMITS,
            ),
        ],
    },
    Card {
        title: "Audiobooks",
        settings: &[setting(
            "books",
            "",
            "Audiobooks folder",
            "",
            Control::Folder("Audiobooks in your home folder"),
        )],
    },
    Card {
        title: "Privacy",
        settings: &[
            setting(
                "search-allowed",
                ASK,
                "Search for podcasts online",
                "Sends your search text to Podcast Index",
                ONLINE,
            ),
            setting(
                "librivox-allowed",
                ASK,
                "Search for free audiobooks online",
                "Sends your search text to LibriVox",
                ONLINE,
            ),
        ],
    },
];

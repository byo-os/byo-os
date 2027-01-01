//! What can be set, in the domain `podcasts`. `PODCASTS.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

pub const DOMAIN: &str = "podcasts";

/// What a permission is if nobody has given it
const ASK: &str = "ask";

/// The other choice is the name of the server.
const ONLINE: Control = Control::Select(&[(ASK, tr_later!("Ask first"))]);

/// How often to look for new episodes, in minutes
const CHECKS: Control = Control::Select(&[
    ("30", tr_later!("Every 30 minutes")),
    ("60", tr_later!("Every hour")),
    ("360", tr_later!("Every 6 hours")),
    ("1440", tr_later!("Every day")),
    ("0", tr_later!("Manually")),
]);

/// How many of the newest episodes of each podcast
const NEWEST: Control = Control::Select(&[
    ("0", tr_later!("Never")),
    ("1", tr_later!("Latest episode of each podcast")),
    ("3", tr_later!("3 latest episodes of each podcast")),
    ("5", tr_later!("5 latest episodes of each podcast")),
]);

/// In GB
const LIMITS: Control = Control::Select(&[
    ("1", tr_later!("1 GB")),
    ("2", tr_later!("2 GB")),
    ("5", tr_later!("5 GB")),
    ("10", tr_later!("10 GB")),
    ("20", tr_later!("20 GB")),
    ("0", tr_later!("No limit")),
]);

pub static CARDS: [Card; 4] = [
    Card {
        title: tr_later!("Podcasts"),
        settings: &[
            setting(
                "check",
                "60",
                tr_later!("Check for new episodes"),
                "",
                CHECKS,
            ),
            setting(
                "play-next",
                "true",
                tr_later!("Continue with Up Next"),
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
        title: tr_later!("Downloads"),
        settings: &[
            setting(
                "download",
                "0",
                tr_later!("Download automatically"),
                "",
                NEWEST,
            ),
            setting(
                "remove-played",
                "true",
                tr_later!("Remove played downloads"),
                "",
                Control::Switch,
            ),
            setting(
                "limit",
                "5",
                tr_later!("Storage limit"),
                tr_later!("Played episodes are removed first"),
                LIMITS,
            ),
        ],
    },
    Card {
        title: tr_later!("Audiobooks"),
        settings: &[setting(
            "books",
            "",
            tr_later!("Audiobooks folder"),
            "",
            Control::Folder(tr_later!("Audiobooks in your home folder")),
        )],
    },
    Card {
        title: tr_later!("Privacy"),
        settings: &[
            setting(
                "search-allowed",
                ASK,
                tr_later!("Search for podcasts online"),
                tr_later!("Sends your search text to Podcast Index"),
                ONLINE,
            ),
            setting(
                "librivox-allowed",
                ASK,
                tr_later!("Search for free audiobooks online"),
                tr_later!("Sends your search text to LibriVox"),
                ONLINE,
            ),
        ],
    },
];

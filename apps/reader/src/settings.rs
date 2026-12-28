//! What can be set, in the domain `reader`. `READER.md` has a list, too.

use byo_kit::settings::{Card, Control, Settings, setting};

use crate::paper::{Colors, Style};

pub const DOMAIN: &str = "reader";

const SMALLEST: f64 = 12.0;
const LARGEST: f64 = 40.0;

pub const THEMES: [(&str, &str); 4] = [
    ("system", "Same as System"),
    ("light", "Light"),
    ("sepia", "Sepia"),
    ("dark", "Dark"),
];

const REFRESH: Control = Control::Select(&[
    ("15", "Every 15 minutes"),
    ("30", "Every 30 minutes"),
    ("60", "Every hour"),
    ("240", "Every 4 hours"),
    ("1440", "Every day"),
    ("0", "Manually"),
]);

pub static CARDS: [Card; 3] = [
    Card {
        title: "Reading",
        settings: &[
            setting(
                "font",
                "",
                "Font",
                "",
                Control::Font {
                    size: "font-size",
                    category: "",
                },
            ),
            setting("font-size", "18", "", "", Control::Hidden),
            setting(
                "spacing",
                "normal",
                "Line spacing",
                "",
                Control::Select(&[("tight", "Tight"), ("normal", "Normal"), ("wide", "Wide")]),
            ),
            setting("theme", "system", "Colors", "", Control::Select(&THEMES)),
            setting("justify", "false", "Justify text", "", Control::Switch),
        ],
    },
    Card {
        title: "Feeds",
        settings: &[
            setting("refresh", "60", "Check for new articles", "", REFRESH),
            // The folders at the side whose feeds aren't shown, one per line
            setting("closed", "", "", "", Control::Hidden),
            setting(
                "mark-scrolled",
                "false",
                "Mark articles as read when scrolled past",
                "",
                Control::Switch,
            ),
            setting(
                "images",
                "true",
                "Show images in articles",
                "Images from other servers are only loaded when you ask",
                Control::Switch,
            ),
        ],
    },
    Card {
        title: "Books",
        settings: &[
            setting(
                "layout",
                "pages",
                "Show books as",
                "",
                Control::Select(&[("pages", "Pages"), ("scroll", "Continuous scroll")]),
            ),
            setting(
                "folder",
                "",
                "Folder",
                "",
                Control::Folder("Books in your Documents folder"),
            ),
        ],
    },
];

/// What texts look like. The width and height are up to where they are.
pub fn style(settings: &Settings) -> Style {
    Style {
        size: size(settings),
        leading: match settings.get("spacing") {
            "tight" => 1.35,
            "wide" => 1.8,
            _ => 1.55,
        },
        family: settings.get("font").to_owned(),
        is_justified: settings.is("justify"),
        colors: Colors::find(settings.get("theme")),
        width: 0.0,
        height: 0.0,
    }
}

fn size(settings: &Settings) -> f64 {
    settings
        .number("font-size")
        .round()
        .clamp(SMALLEST, LARGEST)
}

/// The next size, or nothing if there is none
pub fn resized(settings: &Settings, is_larger: bool) -> Option<f64> {
    let now = size(settings);
    let step = if now >= 24.0 { 2.0 } else { 1.0 };
    let new = if is_larger { now + step } else { now - step };
    (SMALLEST..=LARGEST).contains(&new).then_some(new)
}

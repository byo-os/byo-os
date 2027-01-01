//! What can be set, in the domain `reader`. `READER.md` has a list, too.

use byo_kit::settings::{Card, Control, Settings, setting};
use byo_kit::tr_later;

use crate::paper::{Colors, Style};

pub const DOMAIN: &str = "reader";

const SMALLEST: f64 = 12.0;
const LARGEST: f64 = 40.0;

pub const THEMES: [(&str, &str); 4] = [
    ("system", tr_later!("Same as System")),
    ("light", tr_later!("Light")),
    ("sepia", tr_later!("Sepia")),
    ("dark", tr_later!("Dark")),
];

const REFRESH: Control = Control::Select(&[
    ("15", tr_later!("Every 15 minutes")),
    ("30", tr_later!("Every 30 minutes")),
    ("60", tr_later!("Every hour")),
    ("240", tr_later!("Every 4 hours")),
    ("1440", tr_later!("Every day")),
    ("0", tr_later!("Manually")),
]);

pub static CARDS: [Card; 3] = [
    Card {
        // Translators: A heading above settings for reading articles and books
        title: tr_later!("Reading"),
        settings: &[
            setting(
                "font",
                "",
                tr_later!("Font"),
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
                tr_later!("Line spacing"),
                "",
                Control::Select(&[
                    // Translators: Little space between lines of text
                    ("tight", tr_later!("Tight")),
                    ("normal", tr_later!("spacing", "Normal")),
                    // Translators: Much space between lines of text
                    ("wide", tr_later!("Wide")),
                ]),
            ),
            setting(
                "theme",
                "system",
                tr_later!("Colors"),
                "",
                Control::Select(&THEMES),
            ),
            setting(
                "justify",
                "false",
                tr_later!("Justify text"),
                "",
                Control::Switch,
            ),
        ],
    },
    Card {
        title: tr_later!("Feeds"),
        settings: &[
            setting(
                "refresh",
                "60",
                tr_later!("Check for new articles"),
                "",
                REFRESH,
            ),
            // The folders at the side whose feeds aren't shown, one per line
            setting("closed", "", "", "", Control::Hidden),
            setting(
                "mark-scrolled",
                "false",
                tr_later!("Mark articles as read when scrolled past"),
                "",
                Control::Switch,
            ),
            setting(
                "images",
                "true",
                tr_later!("Show images in articles"),
                tr_later!("Images from other servers are only loaded when you ask"),
                Control::Switch,
            ),
        ],
    },
    Card {
        title: tr_later!("Books"),
        settings: &[
            setting(
                "layout",
                "pages",
                tr_later!("Show books as"),
                "",
                Control::Select(&[
                    ("pages", tr_later!("Pages")),
                    ("scroll", tr_later!("Continuous scroll")),
                ]),
            ),
            setting(
                "folder",
                "",
                tr_later!("Folder"),
                "",
                Control::Folder(tr_later!("Books in your Documents folder")),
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

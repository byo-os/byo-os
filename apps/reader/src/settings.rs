//! What can be set, in the domain `reader`. `READER.md` has a list, too.

use byo_kit::mirror::{CHOICES, Writing};
use byo_kit::settings::{Card, Control, Settings, setting};
use byo_kit::{tr_later, turning};

use crate::paper::{Colors, Style};

pub const DOMAIN: &str = "reader";

const SMALLEST: f64 = 12.0;
const LARGEST: f64 = 40.0;

pub const LAYOUTS: [(&str, &str); 3] = [
    ("pages", tr_later!("Single Page")),
    // Translators: Two pages of a book next to each other
    ("spread", tr_later!("Two Pages")),
    ("scroll", tr_later!("Continuous Scroll")),
];

/// Sizes of pages that stay as they are, however large the window is, in millimeters
pub const PAPERS: [(&str, &str, (f64, f64)); 6] = [
    // Translators: A small paperback
    ("pocket", tr_later!("Pocket Book"), (108.0, 175.0)),
    // Translators: A book with a soft cover, as a size of pages
    ("paperback", tr_later!("Paperback"), (129.0, 198.0)),
    // Translators: A book with a hard cover, as a size of pages
    ("hardcover", tr_later!("Hardcover"), (156.0, 234.0)),
    ("a5", tr_later!("A5"), (148.0, 210.0)),
    ("a4", tr_later!("A4"), (210.0, 297.0)),
    ("letter", tr_later!("US Letter"), (215.9, 279.4)),
];

pub const SIZES: [(&str, &str); 7] = {
    // The text fits the window.
    let mut all = [("auto", tr_later!("Automatic")); 7];
    let mut i = 0;
    while i < PAPERS.len() {
        all[i + 1] = (PAPERS[i].0, PAPERS[i].1);
        i += 1;
    }
    all
};

/// How large pages are in pixels, if that doesn't depend on the window. At 100%, they are about as large as on paper.
pub fn paper(settings: &Settings) -> Option<(f64, f64)> {
    let name = settings.get("page-size");
    let (.., (width, height)) = PAPERS.iter().find(|(id, ..)| *id == name)?;
    let pixels = |mm: f64| (mm / 25.4 * 96.0).round();
    Some((pixels(*width), pixels(*height)))
}

/// Fonts for reading, which come with the system: what they are called, and their families
pub const FONTS: [(&str, &str); 6] = [
    ("Inter", "Inter"),
    ("Source Serif", "Source Serif 4"),
    ("Liberation Serif", "Liberation Serif"),
    ("Nunito", "Nunito"),
    ("Vend Sans", "Vend Sans"),
    ("Geist Mono", "Geist Mono"),
];

pub const THEMES: [(&str, &str); 5] = [
    ("system", tr_later!("Same as System")),
    ("light", tr_later!("Light")),
    ("sepia", tr_later!("Sepia")),
    // Translators: A theme for reading, between light and dark
    ("gray", tr_later!("Gray")),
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

const SENDS: &str = tr_later!("Sends your searches and the books you download to this website");

pub static CARDS: [Card; 4] = [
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
            setting(
                "writing",
                "auto",
                tr_later!("Text direction"),
                tr_later!(
                    "Automatic shows a text as it was published, and Japanese and traditional Mongolian vertically"
                ),
                Control::Select(&CHOICES),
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
                Control::Select(&LAYOUTS),
            ),
            setting(
                "page-size",
                "auto",
                tr_later!("Page size"),
                tr_later!(
                    "Automatic fits the text to the window. With any other size, pages stay the same and can be zoomed"
                ),
                Control::Select(&SIZES),
            ),
            // `fit`, or how many times as large: what the next book begins with
            setting("zoom", "fit", "", "", Control::Hidden),
            setting(
                "turn",
                "curl",
                tr_later!("Page turning"),
                "",
                Control::Select(&turning::CHOICES),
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
    Card {
        title: tr_later!("Free Books"),
        // Not translated, as these are names of websites
        settings: &[
            setting(
                "gutenberg-allowed",
                "false",
                "Project Gutenberg",
                SENDS,
                Control::Switch,
            ),
            setting(
                "wikisource-allowed",
                "false",
                "Wikisource",
                SENDS,
                Control::Switch,
            ),
            setting(
                "archive-allowed",
                "false",
                "Internet Archive",
                SENDS,
                Control::Switch,
            ),
        ],
    },
];

/// Where the lines of a book or an article go: as someone has chosen, as its pages say, or as texts in its language usually do. Any
/// text can be read in any way.
pub fn writing(
    chosen: &str,
    own: Option<Writing>,
    usual: Option<Writing>,
    language: &str,
) -> Writing {
    match chosen {
        "auto" | "" => own.or(usual).unwrap_or_else(|| {
            // Mongolian in this script has no other direction.
            let mut parts = language.split('-');
            match parts.any(|p| p.eq_ignore_ascii_case("Mong")) {
                true => Writing::VerticalLr,
                false => Writing::Horizontal,
            }
        }),
        chosen => Writing::named(chosen),
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directions_of_books() {
        use Writing::{Horizontal, VerticalLr, VerticalRl};
        for (chosen, own, usual, language, writing) in [
            ("auto", None, None, "ja", Horizontal),
            ("auto", None, Some(VerticalRl), "ja", VerticalRl),
            ("auto", Some(VerticalRl), None, "ja", VerticalRl),
            ("auto", Some(Horizontal), Some(VerticalRl), "ja", Horizontal),
            ("auto", None, None, "mn-Mong", VerticalLr),
            (
                "horizontal",
                Some(VerticalRl),
                Some(VerticalRl),
                "ja",
                Horizontal,
            ),
            ("horizontal", None, None, "mn-Mong", Horizontal),
            ("vertical-rl", None, None, "ja-JP", VerticalRl),
            ("vertical-rl", Some(Horizontal), None, "en", VerticalRl),
            ("vertical-lr", Some(VerticalRl), None, "ja", VerticalLr),
        ] {
            assert_eq!(
                super::writing(chosen, own, usual, language),
                writing,
                "{chosen} {language}"
            );
        }
    }
}

//! What can be set, in the domain `browser`. `BROWSER.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

pub const DOMAIN: &str = "browser";

const STARTS: Control = Control::Select(&[
    ("new-tab", tr_later!("New tab")),
    ("before", tr_later!("Tabs from last time")),
    ("page", tr_later!("Homepage")),
]);

const LOOKS: Control = Control::Select(&[
    ("theme", tr_later!("Match the desktop")),
    // Translators: The ordinary look of the browser, next to “Match the desktop”
    ("plain", tr_later!("look", "Standard")),
]);

/// What going back or forward with fingers looks like, see `swipe.rs`
const SWIPES: Control = Control::Select(&[
    ("page", tr_later!("Move the page")),
    ("arrow", tr_later!("Show an arrow")),
]);

/// Those in `address::ENGINES`
const ENGINES: Control = Control::Select(&[
    ("DuckDuckGo", "DuckDuckGo"),
    ("Ecosia", "Ecosia"),
    ("Startpage", "Startpage"),
    ("Qwant", "Qwant"),
    ("Brave", "Brave"),
    ("Kagi", "Kagi"),
    ("Bing", "Bing"),
    ("Google", "Google"),
]);

pub static CARDS: [Card; 3] = [
    Card {
        title: "",
        settings: &[
            setting(
                "start",
                "new-tab",
                tr_later!("On startup, open"),
                "",
                STARTS,
            ),
            setting(
                "start-page",
                "",
                tr_later!("Homepage"),
                "",
                Control::Field("example.org"),
            ),
            setting(
                "tabs-at-the-side",
                "false",
                tr_later!("Show tabs in the sidebar"),
                "",
                Control::Switch,
            ),
            setting(
                "swipe",
                "page",
                tr_later!("Swipe to go back or forward"),
                "",
                SWIPES,
            ),
            setting(
                "downloads",
                "",
                tr_later!("Save downloads to"),
                "",
                Control::Folder(tr_later!("Downloads folder")),
            ),
        ],
    },
    Card {
        // Translators: A heading above settings for searching the web
        title: tr_later!("noun", "Search"),
        settings: &[
            setting(
                "search",
                "DuckDuckGo",
                tr_later!("Search engine"),
                "",
                ENGINES,
            ),
            setting(
                "suggestions",
                "false",
                tr_later!("Show search suggestions"),
                tr_later!("Sends what you type to the search engine"),
                Control::Switch,
            ),
        ],
    },
    Card {
        title: tr_later!("Websites"),
        settings: &[
            setting(
                "block-pop-ups",
                "true",
                tr_later!("Block pop-up windows"),
                "",
                Control::Switch,
            ),
            setting(
                "scripts",
                "true",
                tr_later!("Enable JavaScript"),
                tr_later!("Many websites don’t work without it"),
                Control::Switch,
            ),
            setting(
                "page-controls",
                "theme",
                tr_later!("Buttons and text fields"),
                tr_later!("Lets websites detect your theme, except in private windows"),
                LOOKS,
            ),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_engines_are_there() {
        let Control::Select(engines) = ENGINES else {
            panic!("it is a menu");
        };
        let names = crate::address::ENGINES.iter().map(|(name, _)| *name);
        assert!(names.eq(engines.iter().map(|(name, _)| *name)));
    }
}

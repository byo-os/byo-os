//! What can be set, in the domain `browser`. `BROWSER.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "browser";

const STARTS: Control = Control::Select(&[
    ("new-tab", "New tab"),
    ("before", "Tabs from last time"),
    ("page", "Homepage"),
]);

const LOOKS: Control = Control::Select(&[("theme", "Match the desktop"), ("plain", "Standard")]);

/// What going back or forward with fingers looks like, see `swipe.rs`
const SWIPES: Control = Control::Select(&[("page", "Move the page"), ("arrow", "Show an arrow")]);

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
            setting("start", "new-tab", "On startup, open", "", STARTS),
            setting(
                "start-page",
                "",
                "Homepage",
                "",
                Control::Field("example.org"),
            ),
            setting(
                "tabs-at-the-side",
                "false",
                "Show tabs in the sidebar",
                "",
                Control::Switch,
            ),
            setting("swipe", "page", "Swipe to go back or forward", "", SWIPES),
            setting(
                "downloads",
                "",
                "Save downloads to",
                "",
                Control::Folder("Downloads folder"),
            ),
        ],
    },
    Card {
        title: "Search",
        settings: &[
            setting("search", "DuckDuckGo", "Search engine", "", ENGINES),
            setting(
                "suggestions",
                "false",
                "Show search suggestions",
                "Sends what you type to the search engine",
                Control::Switch,
            ),
        ],
    },
    Card {
        title: "Websites",
        settings: &[
            setting(
                "block-pop-ups",
                "true",
                "Block pop-up windows",
                "",
                Control::Switch,
            ),
            setting(
                "scripts",
                "true",
                "Enable JavaScript",
                "Many websites don’t work without it",
                Control::Switch,
            ),
            setting(
                "page-controls",
                "theme",
                "Buttons and text fields",
                "Lets websites detect your theme, except in private windows",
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

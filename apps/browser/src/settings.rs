//! What can be set, in the domain `browser`. `BROWSER.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "browser";

const STARTS: Control = Control::Select(&[
    ("new-tab", "A new tab"),
    ("before", "What was open last"),
    ("page", "The start page"),
]);

const LOOKS: Control = Control::Select(&[
    ("theme", "Like the desktop"),
    ("plain", "The same everywhere"),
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
            setting("start", "new-tab", "Open with", "", STARTS),
            setting(
                "start-page",
                "",
                "Start page",
                "",
                Control::Field("example.org"),
            ),
            setting(
                "tabs-at-the-side",
                "false",
                "Tabs at the side",
                "",
                Control::Switch,
            ),
            setting(
                "downloads",
                "",
                "Downloads",
                "",
                Control::Folder("Your folder for downloads"),
            ),
        ],
    },
    Card {
        title: "Searching",
        settings: &[
            setting("search", "DuckDuckGo", "Search with", "", ENGINES),
            setting(
                "suggestions",
                "false",
                "Suggestions while typing",
                "What is typed is sent to the search engine",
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
                "Allow scripts",
                "Many websites don’t work without them",
                Control::Switch,
            ),
            setting(
                "page-controls",
                "theme",
                "Buttons and fields",
                "Websites can find out which theme you have. Private windows never show it",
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

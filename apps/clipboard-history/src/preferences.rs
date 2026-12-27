//! What the window with the settings has. What it means is in `byo_clipboard::settings`, as the service has to
//! know it.

use byo_kit::settings::{Card, Control, setting};

pub static CARDS: [Card; 3] = [
    Card {
        title: "",
        settings: &[
            setting(
                "history",
                "true",
                "Keep clipboard history",
                "Turning this off deletes the history, including pinned items",
                Control::Switch,
            ),
            setting(
                "paste",
                "true",
                "Paste chosen item immediately",
                "When off, the item that you choose is only copied",
                Control::Switch,
            ),
            setting(
                "shortcut",
                "",
                "Keyboard shortcut",
                "Example: Meta+Shift+V",
                Control::Field("Default"),
            ),
        ],
    },
    Card {
        title: "Limits",
        settings: &[
            setting(
                "count",
                "200",
                "Maximum number",
                "Pinned items aren’t counted",
                Control::Select(&[("50", "50"), ("200", "200"), ("1000", "1000")]),
            ),
            setting(
                "days",
                "7",
                "Keep for",
                "",
                Control::Select(&[
                    ("1", "1 day"),
                    ("7", "7 days"),
                    ("30", "30 days"),
                    ("365", "1 year"),
                    ("0", "Forever"),
                ]),
            ),
            setting(
                "total",
                "64",
                "Maximum total size",
                "",
                Control::Select(&[("16", "16 MB"), ("64", "64 MB"), ("256", "256 MB")]),
            ),
            setting(
                "largest",
                "16",
                "Maximum item size",
                "",
                Control::Select(&[
                    ("1", "1 MB"),
                    ("4", "4 MB"),
                    ("16", "16 MB"),
                    ("64", "64 MB"),
                ]),
            ),
        ],
    },
    Card {
        title: "Privacy",
        settings: &[
            setting("pictures", "true", "Include images", "", Control::Switch),
            setting(
                "save",
                "false",
                "Save history to disk",
                "The files aren’t encrypted. When off, the history is deleted when you log out.",
                Control::Switch,
            ),
            setting(
                "ignore",
                "",
                "Ignored apps",
                "App IDs, separated by spaces. Password managers are always ignored.",
                Control::Field("org.example.App"),
            ),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use byo_clipboard::settings::{DOMAIN, KEYS};

    #[test]
    fn the_same_as_in_the_service() {
        let all = byo_kit::settings::Settings::new(DOMAIN, "", "", &CARDS);
        let known = KEYS.iter().filter(|(key, _)| *key != "paused");
        assert!(known.clone().all(|(key, value)| all.get(key) == *value));
        let shown = CARDS.iter().map(|c| c.settings.len());
        assert_eq!(shown.sum::<usize>(), known.count());
    }
}

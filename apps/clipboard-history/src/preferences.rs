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
                "Keep what is copied",
                "Turning this off forgets everything",
                Control::Switch,
            ),
            setting(
                "paste",
                "true",
                "Paste what is chosen at once",
                "Otherwise, it is only on the clipboard",
                Control::Switch,
            ),
            setting(
                "menu-bar",
                "true",
                "Show in the menu bar",
                "",
                Control::Switch,
            ),
            setting(
                "shortcut",
                "",
                "Keys",
                "Such as Meta+Shift+V",
                Control::Field("The usual ones"),
            ),
        ],
    },
    Card {
        title: "Limits",
        settings: &[
            setting(
                "count",
                "200",
                "How many",
                "What is pinned doesn’t count",
                Control::Select(&[("50", "50"), ("200", "200"), ("1000", "1000")]),
            ),
            setting(
                "days",
                "7",
                "For how long",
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
                "Memory for all of it",
                "",
                Control::Select(&[("16", "16 MB"), ("64", "64 MB"), ("256", "256 MB")]),
            ),
            setting(
                "largest",
                "16",
                "At most for one",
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
            setting("pictures", "true", "Pictures, too", "", Control::Switch),
            setting(
                "save",
                "false",
                "Keep it on the disk",
                "It is in files that aren’t encrypted then. Otherwise, it is gone when you log out",
                Control::Switch,
            ),
            setting(
                "ignore",
                "",
                "Apps that are left out",
                "Their app-id, with spaces. Password managers always are",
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

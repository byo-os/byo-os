//! What the window with the settings has. What it means is in `byo_clipboard::settings`, as the service has to
//! know it.

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

pub static CARDS: [Card; 3] = [
    Card {
        title: "",
        settings: &[
            setting(
                "history",
                "true",
                tr_later!("Keep clipboard history"),
                tr_later!("Turning this off deletes the history, including pinned items"),
                Control::Switch,
            ),
            setting(
                "paste",
                "true",
                tr_later!("Paste chosen item immediately"),
                tr_later!("When off, the item that you choose is only copied"),
                Control::Switch,
            ),
            setting(
                "shortcut",
                "",
                tr_later!("Keyboard shortcut"),
                tr_later!("Example: Meta+Shift+V"),
                Control::Field(tr_later!("Default")),
            ),
        ],
    },
    Card {
        title: tr_later!("Limits"),
        settings: &[
            setting(
                "count",
                "200",
                tr_later!("Maximum number"),
                tr_later!("Pinned items aren’t counted"),
                Control::Select(&[("50", "50"), ("200", "200"), ("1000", "1000")]),
            ),
            setting(
                "days",
                "7",
                // Translators: For how long copied things are kept. A time follows, such as “7 days”
                tr_later!("Keep for"),
                "",
                Control::Select(&[
                    ("1", tr_later!("1 day")),
                    ("7", tr_later!("7 days")),
                    ("30", tr_later!("30 days")),
                    ("365", tr_later!("1 year")),
                    // Translators: How long what was copied is kept
                    ("0", tr_later!("Forever")),
                ]),
            ),
            setting(
                "total",
                "64",
                tr_later!("Maximum total size"),
                "",
                Control::Select(&[
                    ("16", tr_later!("16 MB")),
                    ("64", tr_later!("64 MB")),
                    ("256", tr_later!("256 MB")),
                ]),
            ),
            setting(
                "largest",
                "16",
                tr_later!("Maximum item size"),
                "",
                Control::Select(&[
                    ("1", tr_later!("1 MB")),
                    ("4", tr_later!("4 MB")),
                    ("16", tr_later!("16 MB")),
                    ("64", tr_later!("64 MB")),
                ]),
            ),
        ],
    },
    Card {
        title: tr_later!("Privacy"),
        settings: &[
            setting(
                "pictures",
                "true",
                tr_later!("Include images"),
                "",
                Control::Switch,
            ),
            setting(
                "save",
                "false",
                tr_later!("Save history to disk"),
                tr_later!(
                    "The files aren’t encrypted. When off, the history is deleted when you log out."
                ),
                Control::Switch,
            ),
            setting(
                "ignore",
                "",
                tr_later!("Ignored apps"),
                tr_later!("App IDs, separated by spaces. Password managers are always ignored."),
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
        let all = byo_kit::settings::Settings::new(byo_kit::here!(), DOMAIN, "", "", &CARDS);
        let known = KEYS.iter().filter(|(key, _)| *key != "paused");
        assert!(known.clone().all(|(key, value)| all.get(key) == *value));
        let shown = CARDS.iter().map(|c| c.settings.len());
        assert_eq!(shown.sum::<usize>(), known.count());
    }
}

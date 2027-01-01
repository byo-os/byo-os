//! What can be set, in the domain `translations`. Which files were open last and which glossary someone has chosen are there, too, but
//! those aren't something to set.

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

pub static CARDS: [Card; 2] = [
    Card {
        // Translators: A heading above the name and email of the person who translates
        title: tr_later!("person", "Translator"),
        settings: &[
            setting("name", "", tr_later!("Name"), "", Control::Field("")),
            setting(
                "email",
                "",
                tr_later!("Email"),
                tr_later!(
                    "Your name and email are saved in files that have a field for the last translator"
                ),
                Control::Field(""),
            ),
        ],
    },
    Card {
        title: tr_later!("Suggestions"),
        settings: &[
            setting(
                "suggest",
                "true",
                tr_later!("Suggest from other files"),
                tr_later!(
                    "Looks for similar texts in files of the same language near the open one"
                ),
                Control::Switch,
            ),
            // `language=path` in each line
            setting("glossaries", "", "", "", Control::Hidden),
        ],
    },
];

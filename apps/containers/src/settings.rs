//! What can be set, in the domain `containers`

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

pub const DOMAIN: &str = "containers";

/// Those of the terminal, as ours should look the same
const TERMINAL: &str = "terminal";

pub static CARDS: [Card; 1] = [Card {
    title: tr_later!("Logs"),
    settings: &[
        setting(
            "log-lines",
            "1000",
            tr_later!("Lines to load"),
            "",
            Control::Select(&[
                ("200", "200"),
                ("1000", "1,000"),
                ("5000", "5,000"),
                ("10000", "10,000"),
            ]),
        ),
        setting(
            "timestamps",
            "false",
            tr_later!("Show timestamps"),
            "",
            Control::Switch,
        ),
        // The one that was chosen last
        // Translators: A program that runs containers, such as Docker
        setting("engine", "", tr_later!("Engine"), "", Control::Hidden),
        setting(
            "font-size",
            "14",
            tr_later!("Font size"),
            "",
            Control::Hidden,
        )
        .of(TERMINAL),
        setting("font-family", "", tr_later!("Font"), "", Control::Hidden).of(TERMINAL),
    ],
}];

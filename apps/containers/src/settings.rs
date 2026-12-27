//! What can be set, in the domain `containers`

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "containers";

/// Those of the terminal, as ours should look the same
const TERMINAL: &str = "terminal";

pub static CARDS: [Card; 1] = [Card {
    title: "Logs",
    settings: &[
        setting(
            "log-lines",
            "1000",
            "Lines to load",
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
            "Show timestamps",
            "",
            Control::Switch,
        ),
        // The one that was chosen last
        setting("engine", "", "Engine", "", Control::Hidden),
        setting("font-size", "14", "Font size", "", Control::Hidden).of(TERMINAL),
        setting("font-family", "", "Font", "", Control::Hidden).of(TERMINAL),
    ],
}];

//! What can be set, in the domain `editor`. Which files were open last is there, too, but that isn't
//! something to set.

use byo_kit::mirror::CHOICES;
use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

/// The monospaced font of the system, as `font-well` calls it. The other one is an empty text.
pub const MONO: &str = "monospace";

const FONT: Control = Control::Font {
    size: "font-size",
    category: "",
};

pub static CARDS: [Card; 2] = [
    Card {
        title: tr_later!("Plain text"),
        settings: &[
            setting("font-family", MONO, tr_later!("Font"), "", FONT),
            setting("font-size", "14", "", "", Control::Hidden),
            setting("wrap", "true", tr_later!("Wrap lines"), "", Control::Switch),
            setting(
                "writing",
                "auto",
                tr_later!("Text direction"),
                "",
                Control::Select(&CHOICES),
            ),
        ],
    },
    Card {
        // Translators: Windows on the screen, not the system of Microsoft
        title: tr_later!("Windows"),
        settings: &[setting(
            "open-in-tabs",
            "false",
            tr_later!("Open files in tabs"),
            tr_later!("Instead of in separate windows"),
            Control::Switch,
        )],
    },
];

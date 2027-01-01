//! What can be set, in the domain `audio-recorder`. The microphone and quality are also below the
//! button for recording.

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

pub const DOMAIN: &str = "audio-recorder";

/// Which others there are is only known later.
const INPUTS: Control = Control::Select(&[("default", tr_later!("Default microphone"))]);

const QUALITIES: Control = Control::Select(&[
    // Translators: The quality for recordings of people who talk, next to “Music”
    ("voice", tr_later!("Speech")),
    ("music", tr_later!("Music")),
]);

/// In the folder of the app
const FOLDER: Control = Control::Folder(tr_later!("App folder"));

pub static CARDS: [Card; 1] = [Card {
    title: "",
    settings: &[
        setting("input", "default", tr_later!("Microphone"), "", INPUTS),
        setting("quality", "voice", tr_later!("Quality"), "", QUALITIES),
        setting("folder", "", tr_later!("Save recordings to"), "", FOLDER),
    ],
}];

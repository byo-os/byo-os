//! What can be set, in the domain `audio-recorder`. The microphone and quality are also below the
//! button for recording.

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "audio-recorder";

/// Which others there are is only known later.
const INPUTS: Control = Control::Select(&[("default", "Default microphone")]);

const QUALITIES: Control = Control::Select(&[("voice", "Speech"), ("music", "Music")]);

/// In the folder of the app
const FOLDER: Control = Control::Folder("App folder");

pub static CARDS: [Card; 1] = [Card {
    title: "",
    settings: &[
        setting("input", "default", "Microphone", "", INPUTS),
        setting("quality", "voice", "Quality", "", QUALITIES),
        setting("folder", "", "Save recordings to", "", FOLDER),
    ],
}];

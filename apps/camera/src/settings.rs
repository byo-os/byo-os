//! What can be set, in the domain `camera`. Most of it is also in the menus, or next to the picture.

use byo_capture::sound::Choice;
use byo_kit::settings::{Card, Control, Settings, setting};
use byo_kit::tr_later;

pub const DOMAIN: &str = "camera";

/// Which others there are is only known later.
const MICROPHONES: Control = Control::Select(&[
    ("default", tr_later!("Default microphone")),
    ("none", tr_later!("None")),
]);

const SIZES: Control = Control::Select(&[("1080", "1080p"), ("720", "720p")]);

/// Where photos and videos are if nothing else was chosen
const FOLDER: Control = Control::Folder("Pictures/Camera");

pub static CARDS: [Card; 2] = [
    Card {
        title: "",
        settings: &[
            setting("folder", "", tr_later!("Save to"), "", FOLDER),
            setting("size", "1080", tr_later!("Resolution"), "", SIZES),
            setting(
                "microphone",
                "default",
                tr_later!("Microphone"),
                "",
                MICROPHONES,
            ),
        ],
    },
    Card {
        title: "",
        settings: &[
            setting(
                "mirror",
                "true",
                tr_later!("Mirror the preview"),
                tr_later!("Cameras on the back are never mirrored."),
                Control::Switch,
            ),
            setting(
                "save-mirrored",
                "false",
                tr_later!("Save as previewed"),
                tr_later!("Photos and videos are mirrored, too."),
                Control::Switch,
            ),
            setting("grid", "false", tr_later!("Show grid"), "", Control::Switch),
            // These are next to the picture.
            setting("camera", "", "", "", Control::Hidden),
            setting("timer", "0", "", "", Control::Hidden),
            setting("effect", "none", "", "", Control::Hidden),
            setting("flash", "false", "", "", Control::Hidden),
        ],
    },
];

pub fn microphone(settings: &Settings) -> Option<Choice> {
    match settings.get("microphone") {
        "none" => None,
        "" | "default" => Some(Choice::Default),
        id => Some(Choice::Input(id.to_owned())),
    }
}

/// The largest size that a camera should have
pub fn size(settings: &Settings) -> (u32, u32) {
    match settings.get("size") {
        "720" => (1280, 720),
        _ => (1920, 1080),
    }
}

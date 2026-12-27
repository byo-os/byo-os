//! What people set in a window, in the domain `task-manager`. How the lists look is there, too, but is
//! simply what it was the last time.

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "task-manager";

const TABS: Control = Control::Select(&[
    ("apps", "Apps"),
    ("processes", "Processes"),
    ("performance", "Performance"),
    ("energy", "Energy"),
    ("tasks", "Tasks"),
]);

const TIMES: Control = Control::Select(&[
    ("1", "Every second"),
    ("2", "Every 2 seconds"),
    ("5", "Every 5 seconds"),
    ("10", "Every 10 seconds"),
]);

pub static CARDS: [Card; 1] = [Card {
    title: "",
    settings: &[
        setting("start", "apps", "Open with", "", TABS),
        setting("every", "2", "Update processes", "", TIMES),
        setting(
            "confirm",
            "true",
            "Ask before quitting apps and processes",
            "",
            Control::Switch,
        ),
    ],
}];

//! What people set in a window, in the domain `task-manager`. How the lists look is there, too, but is
//! simply what it was the last time.

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

pub const DOMAIN: &str = "task-manager";

const TABS: Control = Control::Select(&[
    ("apps", tr_later!("Apps")),
    ("processes", tr_later!("Processes")),
    ("performance", tr_later!("Performance")),
    ("energy", tr_later!("Energy")),
    ("tasks", tr_later!("Tasks")),
]);

const TIMES: Control = Control::Select(&[
    ("1", tr_later!("Every second")),
    ("2", tr_later!("Every 2 seconds")),
    ("5", tr_later!("Every 5 seconds")),
    ("10", tr_later!("Every 10 seconds")),
]);

pub static CARDS: [Card; 1] = [Card {
    title: "",
    settings: &[
        // Translators: Which page is shown when the app starts
        setting("start", "apps", tr_later!("page", "Open with"), "", TABS),
        setting("every", "2", tr_later!("Update processes"), "", TIMES),
        setting(
            "confirm",
            "true",
            tr_later!("Ask before quitting apps and processes"),
            "",
            Control::Switch,
        ),
    ],
}];

//! What can be set, in the domain `agents`. `AGENTS-APP.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

pub const DOMAIN: &str = "agents";

/// Which ones there are is only known later.
const AGENTS: Control = Control::Select(&[("", tr_later!("Last used"))]);

pub static CARDS: [Card; 2] = [
    Card {
        title: tr_later!("New sessions"),
        settings: &[
            setting("agent", "", tr_later!("Agent"), "", AGENTS),
            setting(
                "folder",
                "",
                tr_later!("Folder"),
                "",
                Control::Folder(tr_later!("Last used")),
            ),
        ],
    },
    Card {
        title: "",
        settings: &[
            setting(
                "thoughts",
                "false",
                tr_later!("Show the agent’s thoughts"),
                "",
                Control::Switch,
            ),
            setting(
                "notify",
                "true",
                tr_later!("Notify when an agent is done or waiting"),
                tr_later!("Only if its session isn’t visible"),
                Control::Switch,
            ),
        ],
    },
];

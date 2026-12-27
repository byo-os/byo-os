//! What can be set, in the domain `agents`. `AGENTS-APP.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "agents";

/// Which ones there are is only known later.
const AGENTS: Control = Control::Select(&[("", "Last used")]);

pub static CARDS: [Card; 2] = [
    Card {
        title: "New sessions",
        settings: &[
            setting("agent", "", "Agent", "", AGENTS),
            setting("folder", "", "Folder", "", Control::Folder("Last used")),
        ],
    },
    Card {
        title: "",
        settings: &[
            setting(
                "thoughts",
                "false",
                "Show the agent’s thoughts",
                "",
                Control::Switch,
            ),
            setting(
                "notify",
                "true",
                "Notify when an agent is done or waiting",
                "Only if its session isn’t visible",
                Control::Switch,
            ),
        ],
    },
];

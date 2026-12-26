//! What can be set, in the domain `agents`. `AGENTS-APP.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "agents";

/// Which ones there are is only known later.
const AGENTS: Control = Control::Select(&[("", "The last one")]);

pub static CARDS: [Card; 2] = [
    Card {
        title: "New sessions",
        settings: &[
            setting("agent", "", "Agent", "", AGENTS),
            setting("folder", "", "Folder", "", Control::Folder("The last one")),
        ],
    },
    Card {
        title: "",
        settings: &[
            setting(
                "thoughts",
                "false",
                "Show what agents think",
                "",
                Control::Switch,
            ),
            setting(
                "notify",
                "true",
                "Say when an agent waits",
                "If its session can’t be seen",
                Control::Switch,
            ),
        ],
    },
];

//! What can be set, in the domain `agents`. `AGENTS-APP.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

pub const DOMAIN: &str = "agents";

/// Which ones there are is only known later.
const AGENTS: Control = Control::Select(&[("", tr_later!("Last used"))]);

pub static CARDS: [Card; 3] = [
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
    Card {
        title: tr_later!("Tools for agents"),
        settings: &[
            setting(
                "computer-use",
                "true",
                tr_later!("See and use apps"),
                tr_later!("You’re asked about each app first. Changes apply to new sessions."),
                Control::Switch,
            ),
            setting(
                "drawing",
                "true",
                tr_later!("Draw on the screen"),
                "",
                Control::Switch,
            ),
            setting(
                "desktop-control",
                "true",
                tr_later!("Arrange windows and change settings"),
                tr_later!("You’re asked before each change, and can undo it."),
                Control::Switch,
            ),
            setting(
                "custom-ui",
                "true",
                tr_later!("Show windows of their own"),
                "",
                Control::Switch,
            ),
            setting(
                "blocked-apps",
                "",
                tr_later!("Apps that agents never see"),
                tr_later!("App IDs, separated by spaces"),
                Control::Field("org.example.App"),
            ),
        ],
    },
];

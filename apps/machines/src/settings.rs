//! What the window with the settings has, and the programs of others that are needed.

use std::sync::LazyLock;

use byo_kit::component::{Component, list};
use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "machines";

pub static CARDS: [Card; 1] = [Card {
    title: "",
    settings: &[
        setting(
            "folder",
            "",
            "Machines folder",
            "",
            Control::Folder("Usual folder"),
        ),
        setting(
            "when-closed",
            "ask",
            "Closing the window with running machines",
            "",
            Control::Select(&[
                ("ask", "Ask"),
                ("keep", "Keeps them running"),
                ("shut-down", "Shuts them down"),
            ]),
        ),
        setting(
            "command-key",
            "command",
            "Send ⌘ to machines as",
            "",
            Control::Select(&[
                ("command", "Command or Windows key"),
                ("control", "Control"),
            ]),
        ),
    ],
}];

/// Its packages are only for processors like the one of this computer, as others would be slow.
pub static QEMU: LazyLock<&Component> = LazyLock::new(|| list::component("qemu"));

/// Some have it in a package of its own.
pub static TOOLS: LazyLock<&Component> = LazyLock::new(|| list::component("qemu-tools"));

//! What the window with the settings has, and the programs of others that are needed.

use std::sync::LazyLock;

use byo_kit::component::{Component, list};
use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

pub const DOMAIN: &str = "machines";

pub static CARDS: [Card; 1] = [Card {
    title: "",
    settings: &[
        setting(
            "folder",
            "",
            tr_later!("Machines folder"),
            "",
            Control::Folder(tr_later!("Default folder for new machines")),
        ),
        setting(
            "when-closed",
            "ask",
            tr_later!("Closing the window with running machines"),
            "",
            Control::Select(&[
                // Translators: An option in the settings: ask each time
                ("ask", tr_later!("Ask")),
                ("keep", tr_later!("Keeps them running")),
                ("shut-down", tr_later!("Shuts them down")),
            ]),
        ),
        setting(
            "command-key",
            "command",
            tr_later!("Send ⌘ to machines as"),
            "",
            Control::Select(&[
                ("command", tr_later!("Command or Windows key")),
                // Translators: The key Ctrl on a keyboard
                ("control", tr_later!("Control")),
            ]),
        ),
    ],
}];

/// Its packages are only for processors like the one of this computer, as others would be slow.
pub static QEMU: LazyLock<&Component> = LazyLock::new(|| list::component("qemu"));

/// Some have it in a package of its own.
pub static TOOLS: LazyLock<&Component> = LazyLock::new(|| list::component("qemu-tools"));

//! What the window with the settings has, and the programs of others that are needed.

use byo_kit::component::{Component, Manager, Package};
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

const WHY: &str =
    "Virtual machines run in this free program. It runs separately, and only for this app.";

/// Only the part for processors like the one of this computer, as others would be slow
const fn by_processor(x86: &'static str, arm: &'static str) -> &'static str {
    if cfg!(target_arch = "aarch64") {
        arm
    } else {
        x86
    }
}

pub static QEMU: Component = Component {
    name: "QEMU",
    why: WHY,
    from: "qemu.org",
    license: "GPL 2",
    size: "",
    download: None,
    packages: &[
        Package::new(
            Manager::Apt,
            by_processor("qemu-system-x86", "qemu-system-arm"),
        ),
        Package::new(
            Manager::Dnf,
            by_processor("qemu-system-x86", "qemu-system-aarch64"),
        ),
        Package::new(
            Manager::Pacman,
            by_processor("qemu-desktop", "qemu-system-aarch64"),
        ),
        Package::new(Manager::Zypper, by_processor("qemu-x86", "qemu-arm")),
        Package::new(
            Manager::Apk,
            by_processor("qemu-system-x86_64", "qemu-system-aarch64"),
        ),
        Package::new(Manager::Brew, "qemu"),
        Package::new(Manager::Nix, "qemu"),
    ],
};

/// Some have it in a package of its own.
pub static TOOLS: Component = Component {
    name: "QEMU Disk Tools",
    why: "New machines and snapshots need the program “qemu-img”, which is part of QEMU.",
    from: "qemu.org",
    license: "GPL 2",
    size: "",
    download: None,
    packages: &[
        Package::new(Manager::Apt, "qemu-utils"),
        Package::new(Manager::Dnf, "qemu-img"),
        Package::new(Manager::Pacman, "qemu-img"),
        Package::new(Manager::Zypper, "qemu-tools"),
        Package::new(Manager::Apk, "qemu-img"),
        Package::new(Manager::Brew, "qemu"),
        Package::new(Manager::Nix, "qemu"),
    ],
};

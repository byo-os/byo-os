//! What the permissions of apps are called, in the language of whoever reads it. The orchestrator has no translations itself, and says it in
//! English.

use crate::{tr_later, tr_now};

/// The name of each in `firewall.toml`, what people see, and what it says about it
const ALL: [(&str, &str, &str); 17] = [
    (
        "screen",
        tr_later!("Screen recording"),
        tr_later!("It can see everything on your screen, including other apps."),
    ),
    (
        "control",
        // Translators: The name of a permission for apps, in a list and as a heading
        tr_later!("Control other apps"),
        tr_later!("It can type and click in other apps as if it were you."),
    ),
    (
        "codes",
        // Translators: The name of a permission for apps, in a list and as a heading
        tr_later!("Scanning codes"),
        tr_later!(
            "It can turn on the camera to read QR codes. It gets the text of the codes, but no pictures."
        ),
    ),
    (
        "contacts",
        tr_later!("Contacts"),
        tr_later!("It can read and change everyone in your address books."),
    ),
    (
        "mail",
        tr_later!("Mail"),
        tr_later!("It can read all of your mail and send mail in your name."),
    ),
    (
        "chat",
        tr_later!("Messages"),
        tr_later!("It can read all of your messages and send messages in your name."),
    ),
    (
        "reminders",
        tr_later!("Reminders"),
        tr_later!("It can read and change all of your reminders."),
    ),
    (
        "calendars",
        tr_later!("Calendars"),
        tr_later!("It can read and change all of your events."),
    ),
    (
        "writing-tools",
        tr_later!("Writing Tools"),
        tr_later!(
            "It can have text rewritten, translated and summarized by the provider you’ve chosen in Settings."
        ),
    ),
    (
        "passwords",
        tr_later!("Passwords"),
        tr_later!("It can read all of your passwords while they’re unlocked."),
    ),
    (
        "notifications",
        tr_later!("Notifications"),
        tr_later!("It can show notifications while you use other apps."),
    ),
    (
        "shortcuts",
        tr_later!("Global keyboard shortcuts"),
        tr_later!("It can respond to certain keys while you use other apps."),
    ),
    (
        "clipboard",
        tr_later!("Clipboard"),
        tr_later!("It can read what you’ve copied, even if you don’t paste it."),
    ),
    (
        "nearby",
        tr_later!("Nearby networks and devices"),
        tr_later!("It can see their names, which can reveal your location."),
    ),
    (
        "widget-visibility",
        // Translators: The name of a permission for apps, in a list and as a heading
        tr_later!("When widgets are visible"),
        tr_later!(
            "Its widgets can update as soon as you see them. It gets to know when you look at them."
        ),
    ),
    (
        "files",
        tr_later!("All files"),
        tr_later!("It can read and change everything in your home folder and on other disks."),
    ),
    (
        "network",
        tr_later!("Internet and local network"),
        tr_later!("It can send any data it has access to over the network."),
    ),
];

/// Something that the orchestrator says about one: its label or its note. Others may be in the right language already.
pub fn said(text: &str) -> &str {
    let mut all = ALL.iter().flat_map(|(_, label, note)| [label, note]);
    all.find(|k| **k == text).map_or(text, |k| tr_now!(k))
}

/// What the one with this name is called, such as `nearby`. People can also have others in their `system.toml`.
pub fn label(name: &str) -> &str {
    let found = ALL.iter().find(|(n, ..)| *n == name);
    found.map_or(name, |(_, label, _)| tr_now!(label))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whoever adds a permission there has to add its words here.
    #[test]
    fn all_of_the_orchestrator() {
        let rules = include_str!("../../../system/orchestrator/src/firewall.toml");
        let mut all = Vec::new();
        for permission in rules.split("\n[permission.").skip(1) {
            let text = |key: &str| {
                let value = permission.lines().find_map(|l| l.strip_prefix(key));
                value.and_then(|v| v.strip_suffix('"')).unwrap()
            };
            let name = permission.split(']').next().unwrap();
            all.push((name, text("label = \""), text("note = \"")));
        }
        assert_eq!(all, ALL);
    }
}

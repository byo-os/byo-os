//! What the orchestrator and others say, in the language of whoever reads it. The orchestrator has no translations itself.

use byo_kit::{tr, tr_later, tr_now};

/// What it says about permissions, and what can happen with other rules
const KNOWN: [&str; 26] = [
    tr_later!("It can see everything on your screen, including other apps."),
    tr_later!("It can type and click in other apps as if it were you."),
    tr_later!(
        "It can turn on the camera to read QR codes. It gets the text of the codes, but no pictures."
    ),
    tr_later!("It can read and change everyone in your address books."),
    tr_later!("It can read all of your mail and send mail in your name."),
    tr_later!("It can read all of your messages and send messages in your name."),
    tr_later!("It can read and change all of your reminders."),
    tr_later!("It can read and change all of your events."),
    tr_later!(
        "It can have text rewritten, translated and summarized by the provider you’ve chosen in Settings."
    ),
    tr_later!("It can read all of your passwords while they’re unlocked."),
    tr_later!("It can show notifications while you use other apps."),
    tr_later!("It can respond to certain keys while you use other apps."),
    tr_later!("It can read what you’ve copied, even if you don’t paste it."),
    tr_later!("It can see their names, which can reveal your location."),
    tr_later!(
        "Its widgets can update as soon as you see them. It gets to know when you look at them."
    ),
    tr_later!("It can read and change everything in your home folder and on other disks."),
    tr_later!("It can send any data it has access to over the network."),
    tr_later!("Allows everything, including typing in other apps and seeing your screen."),
    tr_later!("Allows reading your passwords while they’re unlocked."),
    tr_later!("Allows reading or simulating what you type and click."),
    tr_later!("Allows seeing what’s on your screen."),
    tr_later!("Allows reading what you’ve copied."),
    tr_later!("Allows starting, quitting or changing other programs."),
    tr_later!("Allows changing what others can connect to on this computer."),
    tr_later!("Applies to more than one program."),
    tr_later!("Parts of the desktop may stop working."),
];

/// Something that the orchestrator may have said. Devices, for example, say it in the right language already.
pub fn known(text: &str) -> &str {
    let known = KNOWN.iter().find(|k| **k == text);
    known.map_or(text, |k| tr_now!(k))
}

/// The title of a question
pub fn title(name: &str, question: &str) -> String {
    // Connected devices ask whole questions.
    if question.ends_with(['?', '？', '؟']) {
        return question.to_owned();
    }
    // Translators: {question} is the rest of the sentence, such as “control other apps”
    whole(name, question).unwrap_or_else(|| tr!("Allow “{name}” to {question}?", name, question))
}

/// The questions that are always there are whole sentences.
fn whole(name: &str, question: &str) -> Option<String> {
    Some(match question {
        "see and record your screen" => tr!("Allow “{name}” to see and record your screen?", name),
        "control other apps" => tr!("Allow “{name}” to control other apps?", name),
        "use the camera to scan codes" => {
            tr!("Allow “{name}” to use the camera to scan codes?", name)
        }
        "use your contacts" => tr!("Allow “{name}” to use your contacts?", name),
        "use your mail" => tr!("Allow “{name}” to use your mail?", name),
        "use your messages" => tr!("Allow “{name}” to use your messages?", name),
        "use your reminders" => tr!("Allow “{name}” to use your reminders?", name),
        "use your calendars" => tr!("Allow “{name}” to use your calendars?", name),
        "use Writing Tools" => tr!("Allow “{name}” to use Writing Tools?", name),
        "read your passwords" => tr!("Allow “{name}” to read your passwords?", name),
        "send you notifications" => tr!("Allow “{name}” to send you notifications?", name),
        "use global keyboard shortcuts" => {
            tr!("Allow “{name}” to use global keyboard shortcuts?", name)
        }
        "read your clipboard" => tr!("Allow “{name}” to read your clipboard?", name),
        "find nearby networks and devices" => {
            tr!("Allow “{name}” to find nearby networks and devices?", name)
        }
        "know when you look at its widgets" => {
            tr!("Allow “{name}” to know when you look at its widgets?", name)
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whoever adds a permission there has to add its texts here.
    #[test]
    fn all_of_the_orchestrator() {
        let rules = include_str!("../../../system/orchestrator/src/firewall.toml");
        let mut count = 0;
        for line in rules.lines() {
            let text = |key: &str| line.strip_prefix(key)?.strip_suffix('"');
            if let Some(question) = text("question = \"") {
                let usual = format!("Allow “Notes” to {question}?");
                assert_eq!(whole("Notes", question), Some(usual), "{question}");
                count += 1;
            }
            if let Some(note) = text("note = \"") {
                assert!(KNOWN.contains(&note), "{note}");
            }
        }
        assert!(count > 10);
    }
}

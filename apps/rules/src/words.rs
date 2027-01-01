//! What rules mean, for people.

use byo_kit::{formats, tr, tr_later, tr_now};
use byo_orchestrator::people;

/// What the orchestrator says about rules, which has no translations itself
const RISKS: [&str; 9] = [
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

/// What can happen with a rule
pub fn risk(name: &str) -> &'static str {
    let text = people::in_words(name);
    let known = RISKS.iter().find(|r| **r == text);
    tr_now!(known.copied().unwrap_or(text))
}
/// Something that a rule can be about
pub struct Action {
    pub name: &'static str,
    pub label: &'static str,
    /// What the fields for its names are called. There are none for `all`.
    pub what: &'static str,
    pub part: &'static str,
    pub has_target: bool,
}

const fn action(
    name: &'static str,
    label: &'static str,
    what: &'static str,
    part: &'static str,
) -> Action {
    Action {
        name,
        label,
        what,
        part,
        has_target: matches!(name.as_bytes(), b"event" | b"ask"),
    }
}

pub const ACTIONS: [Action; 11] = [
    action(
        "make",
        tr_later!("Create objects"),
        tr_later!("Object type"),
        "",
    ),
    action(
        "observe",
        tr_later!("See objects"),
        tr_later!("Object type"),
        "",
    ),
    action(
        "claim",
        tr_later!("Render objects"),
        tr_later!("Object type"),
        "",
    ),
    action(
        "event",
        tr_later!("Send events"),
        tr_later!("Object type"),
        tr_later!("program", "Event"),
    ),
    action(
        "tap",
        tr_later!("Read events"),
        tr_later!("Object type"),
        tr_later!("program", "Event"),
    ),
    action(
        "ask",
        tr_later!("Send requests"),
        tr_later!("Object type"),
        // Translators: The kind of request that a program sends to another one
        tr_later!("Request"),
    ),
    action(
        "handle",
        tr_later!("Answer requests"),
        tr_later!("Object type"),
        tr_later!("Request"),
    ),
    action(
        "start",
        tr_later!("Start programs"),
        tr_later!("Program"),
        "",
    ),
    action("end", tr_later!("Quit programs"), tr_later!("Program"), ""),
    action(
        "set",
        tr_later!("Set environment variables"),
        // Translators: An environment variable of a program
        tr_later!("Variable"),
        "",
    ),
    action("all", tr_later!("Everything"), "", ""),
];

pub fn find(name: &str) -> &'static Action {
    let mut all = ACTIONS.iter();
    all.find(|a| a.name == name).unwrap_or(&ACTIONS[0])
}

/// What stands between a type and a name
pub fn separator(action: &str) -> Option<char> {
    match action {
        "tap" | "event" => Some('!'),
        "handle" | "ask" => Some('?'),
        _ => None,
    }
}

/// The words of a rule: whether it allows something, what, the type, the name and whose
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Pieces<'a> {
    pub allows: bool,
    pub action: &'a str,
    pub what: &'a str,
    pub part: &'a str,
    pub of: &'a str,
}

impl<'a> Pieces<'a> {
    /// Also if some are missing, as someone may still be typing
    pub fn read(rule: &'a str) -> Self {
        let mut words = rule.split_whitespace();
        let allows = words.next() == Some("allow");
        let action = words.next().unwrap_or_default();
        let name = words.next().unwrap_or_default();
        let (what, part) = match separator(action) {
            Some(separator) => name.split_once(separator).unwrap_or((name, "")),
            None => (name, ""),
        };
        let of = match words.next() {
            Some("to") => words.next().unwrap_or_default(),
            _ => "",
        };
        Self {
            allows,
            action,
            what,
            part,
            of,
        }
    }

    pub fn rule(&self) -> String {
        let start = if self.allows { "allow" } else { "deny" };
        let mut rule = format!("{start} {}", self.action);
        if self.action == "all" {
            return rule;
        }
        // People write spaces after commas, which rules don't have.
        let add = |rule: &mut String, names: &str| rule.extend(names.split_whitespace());
        rule.push(' ');
        add(&mut rule, self.what);
        if let Some(separator) = separator(self.action) {
            rule.push(separator);
            add(&mut rule, self.part);
        }
        if !self.of.is_empty() && find(self.action).has_target {
            rule += " to ";
            add(&mut rule, self.of);
        }
        rule
    }

    /// What it is about, such as “Send click events to button in notes”
    pub fn sentence(&self) -> String {
        // “all” chooses another form of the sentences.
        let list = |names: &str| match names {
            "*" => "all".to_owned(),
            names => formats::list(&names.split(',').map(str::trim).collect::<Vec<_>>()),
        };
        let (objects, names) = (list(self.what), list(self.part));
        // Translators: {objects} are names of types, such as “button”, and {names} those of events or requests
        let text = match self.action {
            "make" => tr!(
                "{objects, select, all {Create objects of all types} other {Create objects of {objects}}}",
                objects
            ),
            "observe" => tr!(
                "{objects, select, all {See objects of all types} other {See objects of {objects}}}",
                objects
            ),
            "claim" => tr!(
                "{objects, select, all {Render objects of all types} other {Render objects of {objects}}}",
                objects
            ),
            "event" => tr!(
                "{names, select, all {Send all events} other {Send {names} events}} to {objects, select, all {all types} other {{objects}}}",
                names,
                objects
            ),
            "tap" => tr!(
                "{names, select, all {Read all events} other {Read {names} events}} of {objects, select, all {all types} other {{objects}}}",
                names,
                objects
            ),
            "ask" => tr!(
                "{names, select, all {Send all requests} other {Send {names} requests}} to {objects, select, all {all types} other {{objects}}}",
                names,
                objects
            ),
            "handle" => tr!(
                "{names, select, all {Answer all requests} other {Answer {names} requests}} for {objects, select, all {all types} other {{objects}}}",
                names,
                objects
            ),
            "start" => tr!(
                "{objects, select, all {Start all programs} other {Start {objects}}}",
                objects
            ),
            "end" => tr!(
                "{objects, select, all {Quit all programs} other {Quit {objects}}}",
                objects
            ),
            "set" => tr!(
                "{objects, select, all {Set all environment variables} other {Set {objects}}}",
                objects
            ),
            "all" => tr!("Everything").to_owned(),
            other => other.to_owned(),
        };
        match self.of {
            "" => text,
            // Translators: {action} is a whole sentence, such as “Send click events to button”
            "*" => tr!("{action} in all programs", action = text),
            of => tr!("{action} in {programs}", action = text, programs = list(of)),
        }
    }
}

/// What is wrong with a rule, without the rule itself, which is next to it
pub fn mistake(why: &str) -> String {
    let rest = why.strip_prefix("rule '");
    let rest = rest.and_then(|r| Some(r.split_once("': ")?.1));
    // Translators: {error} is technical, and in English
    tr!(
        "This rule isn’t valid: {error}.",
        error = rest.unwrap_or(why)
    )
}

/// Why nothing was saved
pub fn not_saved(error: &str) -> (&'static str, String) {
    let text = match error {
        "not-allowed" => return (tr!("The changes weren’t allowed"), String::new()),
        "busy" => tr!("Another change is waiting for confirmation."),
        "changed" => {
            tr!(
                "The rules have changed in the meantime. Check your changes, then apply them again."
            )
        }
        "not-saved" => tr!("The file with your rules can’t be written."),
        "nobody-to-ask" => {
            tr!("Changes have to be confirmed, but byo-permissions isn’t running.")
        }
        "unhandled" => tr!("The orchestrator isn’t responding."),
        other => return (tr!("The changes couldn’t be applied"), mistake(other)),
    };
    (tr!("The changes couldn’t be applied"), text.to_owned())
}

/// Why something is allowed or not, from the answer to `?try-rule`
pub fn reason(by: &str, rule: &str, name: &str) -> String {
    match by {
        "own" => tr!("Programs can always send this to their own objects.").to_owned(),
        "permission" => tr!("The permission “{name}” in Settings decides.", name),
        "process" => tr!(
            "Decided by “{rule}”, which system.toml has for this program.",
            rule
        ),
        "profile" => tr!("Decided by “{rule}” in the profile “{name}”.", rule, name),
        "people" => tr!("Decided by your rule “{rule}”.", rule),
        _ => tr!("No rule covers this.").to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        for rule in [
            "allow all",
            "deny make ime,seat",
            "allow event view!click,press to notes",
            "deny ask *?paste",
            "allow start *",
        ] {
            assert_eq!(Pieces::read(rule).rule(), rule);
        }
        let pieces = Pieces {
            allows: true,
            action: "observe",
            what: "view, text",
            ..Pieces::default()
        };
        assert_eq!(pieces.rule(), "allow observe view,text");
        // Someone is still typing.
        assert_eq!(Pieces::read(""), Pieces::default());
        assert_eq!(Pieces::read("allow tap view").rule(), "allow tap view!");
    }

    #[test]
    fn sentences() {
        for (rule, sentence) in [
            ("allow all", "Everything"),
            ("deny make ime,seat", "Create objects of ime and seat"),
            (
                "allow event view!* to notes",
                "Send all events to view in notes",
            ),
            ("deny ask *?paste", "Send paste requests to all types"),
            ("allow start *", "Start all programs"),
        ] {
            assert_eq!(Pieces::read(rule).sentence(), sentence);
        }
    }

    #[test]
    fn mistakes() {
        assert_eq!(
            mistake("rule 'allow x': there is no such action"),
            "This rule isn’t valid: there is no such action."
        );
        assert_eq!(not_saved("not-allowed").1, "");
        assert!(not_saved("rule 'x': no").1.contains("no."));
    }

    #[test]
    fn all_actions_are_known() {
        for action in ACTIONS.iter().filter(|a| a.name != "all") {
            let known = byo_orchestrator::firewall::Action::named(action.name);
            let known = known.unwrap_or_else(|| panic!("{}", action.name));
            assert_eq!(known.separator(), separator(action.name));
            assert_eq!(!action.part.is_empty(), known.separator().is_some());
        }
    }
}

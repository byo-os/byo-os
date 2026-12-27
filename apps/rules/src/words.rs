//! What rules mean, for people.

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
    action("make", "Create objects", "Object type", ""),
    action("observe", "See objects", "Object type", ""),
    action("claim", "Render objects", "Object type", ""),
    action("event", "Send events", "Object type", "Event"),
    action("tap", "Read events", "Object type", "Event"),
    action("ask", "Send requests", "Object type", "Request"),
    action("handle", "Answer requests", "Object type", "Request"),
    action("start", "Start programs", "Program", ""),
    action("end", "Quit programs", "Program", ""),
    action("set", "Set environment variables", "Variable", ""),
    action("all", "Everything", "", ""),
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
        let list = |names: &str| names.replace(',', ", ");
        let what = |any: &str| match self.what {
            "*" => any.to_owned(),
            names => list(names),
        };
        let objects = what("all types");
        let part = |of: &str| match self.part {
            "*" => format!("all {of}"),
            names => format!("{} {of}", list(names)),
        };
        let mut text = match self.action {
            "make" => format!("Create objects of {objects}"),
            "observe" => format!("See objects of {objects}"),
            "claim" => format!("Render objects of {objects}"),
            "event" => format!("Send {} to {objects}", part("events")),
            "tap" => format!("Read {} of {objects}", part("events")),
            "ask" => format!("Send {} to {objects}", part("requests")),
            "handle" => format!("Answer {} for {objects}", part("requests")),
            "start" => format!("Start {}", what("all programs")),
            "end" => format!("Quit {}", what("all programs")),
            "set" => format!("Set {}", what("all environment variables")),
            "all" => "Everything".to_owned(),
            other => other.to_owned(),
        };
        if !self.of.is_empty() {
            text += &format!(" in {}", list(self.of));
        }
        text
    }
}

/// What is wrong with a rule, without the rule itself, which is next to it
pub fn mistake(why: &str) -> String {
    let rest = why.strip_prefix("rule '");
    let rest = rest.and_then(|r| Some(r.split_once("': ")?.1));
    format!("This rule isn’t valid: {}.", rest.unwrap_or(why))
}

/// Why nothing was saved
pub fn not_saved(error: &str) -> (&'static str, String) {
    let text = match error {
        "not-allowed" => return ("The changes weren’t allowed", String::new()),
        "busy" => "Another change is waiting for confirmation.",
        "changed" => {
            "The rules have changed in the meantime. Check your changes, then apply them again."
        }
        "not-saved" => "The file with your rules can’t be written.",
        "nobody-to-ask" => "Changes have to be confirmed, but byo-permissions isn’t running.",
        "unhandled" => "The orchestrator isn’t responding.",
        other => return ("The changes couldn’t be applied", mistake(other)),
    };
    ("The changes couldn’t be applied", text.to_owned())
}

/// Why something is allowed or not, from the answer to `?try-rule`
pub fn reason(by: &str, rule: &str, name: &str) -> String {
    match by {
        "own" => "Programs can always send this to their own objects.".to_owned(),
        "permission" => format!("The permission “{name}” in Settings decides."),
        "process" => format!("Decided by “{rule}”, which system.toml has for this program."),
        "profile" => format!("Decided by “{rule}” in the profile “{name}”."),
        "people" => format!("Decided by your rule “{rule}”."),
        _ => "No rule covers this.".to_owned(),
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
            ("deny make ime,seat", "Create objects of ime, seat"),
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

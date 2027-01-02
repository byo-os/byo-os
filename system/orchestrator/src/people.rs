//! Rules that people have added themselves, with the app `byo-rules`.
//!
//! They are in a file of their own, `rules.toml` in the folder for settings, so `system.toml` stays as it
//! is. The same parser reads them as those in there. A mistake in this file never keeps anything from
//! starting: a rule that makes no sense isn't used, and the app says why. See "Rules of people" in
//! `FIREWALL.md` for what they can't do, and why no program can add one by itself.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::firewall::{Firewall, Rule};

/// The app that changes them. Rules of people can't take anything away from it.
pub const APP: &str = "app-byo-rules";

/// The type of the object that `byo-permissions` shows before anything changes.
pub const QUESTION: &str = "rules-question";

/// How many there can be, and how long one of them
const MOST: usize = 500;
const LONGEST: usize = 500;

const HEADER: &str = "\
# Your own rules for what programs may do to each other, from the app Firewall. The last one that fits counts.
# If something doesn't work any more, `byo-orchestrator --safe` starts without them. See FIREWALL.md.

";

/// A rule, and what it is for: a process by its name, which can have `*` in it, or a profile
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct Own {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub process: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub profile: String,
    pub rule: String,
    /// Only for an app with this program, as another one could have the same name
    #[serde(skip_serializing_if = "String::is_empty")]
    pub program: String,
    /// It is only kept for later.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
}

/// All of them, as in the file. They count in this order.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Owns {
    pub rule: Vec<Own>,
}

impl Own {
    /// Whether it makes sense without looking at what the rule says. What is in one is shown to people
    /// when they are asked, so it must not look like something else.
    pub fn check(&self) -> Result<(), String> {
        if self.process.is_empty() == self.profile.is_empty() {
            return Err("it has to be for a process or a profile".into());
        }
        let is_plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '*');
        let is_name = |name: &str| name.len() <= LONGEST && name.chars().all(is_plain);
        if !is_name(&self.process) || !is_name(&self.profile) {
            return Err("this can't be the name of a process or profile".into());
        }
        let is_shown = |c: char| c.is_ascii_graphic() || c == ' ';
        if self.rule.len() > LONGEST || !self.rule.chars().all(is_shown) {
            return Err("it has characters in it that no rule has, or it is too long".into());
        }
        let is_path = |p: &str| p.starts_with('/') && !p.chars().any(char::is_control);
        if !self.program.is_empty() && (self.process.is_empty() || !is_path(&self.program)) {
            return Err("this can't be a program".into());
        }
        Ok(())
    }

    /// What it is for, as in the title of a page
    pub fn subject(&self) -> String {
        match self.profile.as_str() {
            "" => self.process.clone(),
            profile => format!("profile {profile}"),
        }
    }

    /// As people see it before they agree
    fn line(&self) -> String {
        let off = if self.off { " (off)" } else { "" };
        format!("{}: {}{off}", self.subject(), self.rule)
    }
}

/// Where they are kept
pub fn default_file() -> Option<PathBuf> {
    let absolute = |name| {
        let folder = std::env::var_os(name).map(PathBuf::from);
        folder.filter(|f| f.is_absolute())
    };
    let config = absolute("XDG_CONFIG_HOME").or_else(|| Some(absolute("HOME")?.join(".config")));
    Some(config?.join("byo-os/rules.toml"))
}

/// Everything in a file that is a rule at all, and what is wrong with the rest
pub fn read(content: &str) -> (Vec<Own>, String) {
    let table: toml::Table = match toml::from_str(content) {
        Ok(table) => table,
        Err(e) => return (Vec::new(), e.message().to_owned()),
    };
    let mut trouble = Vec::new();
    let odd = table.keys().filter(|k| *k != "rule");
    trouble.extend(odd.map(|k| format!("'{k}' means nothing here")));
    let all = match table.get("rule") {
        Some(toml::Value::Array(all)) => all.as_slice(),
        Some(_) => {
            trouble.push("'rule' has to be a list".into());
            &[]
        }
        None => &[],
    };
    if all.len() > MOST {
        trouble.push(format!("only the first {MOST} rules are used"));
    }
    let mut owns = Vec::new();
    for (i, one) in all.iter().take(MOST).enumerate() {
        match one.clone().try_into::<Own>() {
            Ok(own) => owns.push(tidy(own)),
            Err(e) => trouble.push(format!("rule {}: {}", i + 1, e.message())),
        }
    }
    (owns, trouble.join("; "))
}

/// The same for what a program wants to have saved, where nothing may be wrong
pub fn read_new(content: &str, firewall: &Firewall) -> Result<Vec<Own>, String> {
    let all: Owns = toml::from_str(content).map_err(|e| e.message().to_owned())?;
    if all.rule.len() > MOST {
        return Err(format!("there can't be more than {MOST} rules"));
    }
    let all: Vec<Own> = all.rule.into_iter().map(tidy).collect();
    for own in &all {
        firewall.check_own(own)?;
    }
    Ok(all)
}

/// With one space between words
fn tidy(own: Own) -> Own {
    let words: Vec<_> = own.rule.split(' ').filter(|w| !w.is_empty()).collect();
    Own {
        rule: words.join(" "),
        ..own
    }
}

pub fn write(owns: &[Own]) -> String {
    let all = Owns {
        rule: owns.to_vec(),
    };
    toml::to_string(&all).expect("these are only words")
}

/// Replace the file, and keep what was there before next to it.
pub fn save(file: &Path, owns: &[Own]) -> io::Result<()> {
    if file.exists() {
        std::fs::copy(file, file.with_extension("toml.old"))?;
    }
    crate::permissions::write(file, &format!("{HEADER}{}", write(owns)))
}

/// What is different between two lists, for whoever has to agree
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Difference {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    /// Some that are in both have another order.
    pub is_moved: bool,
    /// See [`risks`]
    pub risks: Vec<&'static str>,
}

impl Difference {
    pub fn of(old: &[Own], new: &[Own], firewall: &Firewall) -> Self {
        // What is there twice also has to go twice.
        let without = |all: &[Own], others: &[Own]| {
            let mut others = others.to_vec();
            let mut rest = all.to_vec();
            rest.retain(|own| match others.iter().position(|o| o == own) {
                Some(at) => {
                    others.remove(at);
                    false
                }
                None => true,
            });
            rest
        };
        let (added, removed) = (without(new, old), without(old, new));
        let (kept, before) = (without(new, &added), without(old, &removed));
        let is_moved = kept != before;
        let is_on = |own: &&Own| !own.off;
        let mut risks: Vec<_> = Vec::new();
        for (owns, is_new) in [(&added, true), (&removed, false)] {
            for own in owns.iter().filter(is_on) {
                risks.extend(risks_of(own, is_new, firewall));
            }
        }
        if is_moved {
            // One that allows something could come after one that doesn't now.
            for own in kept.iter().filter(is_on) {
                risks.extend(risks_of(own, true, firewall));
            }
        }
        risks.sort_unstable_by_key(|r| RISKS.iter().position(|k| k == r));
        risks.dedup();
        let lines = |all: &[Own]| all.iter().map(Own::line).collect();
        Self {
            added: lines(&added),
            removed: lines(&removed),
            is_moved,
            risks,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && !self.is_moved
    }
}

/// What a change can lead to, the worst first: `all` allows everything, `passwords` gives away those
/// of the person, `typing` has to do with what someone types or clicks, `screen` with what one sees,
/// `clipboard` with what was copied, `programs` starts, ends or changes others, `network` changes
/// the firewall of the computer, `everyone` is for more than one program, and `desktop` could keep parts of the desktop from working.
pub const RISKS: [&str; 9] = [
    "all",
    "passwords",
    "typing",
    "screen",
    "clipboard",
    "programs",
    "network",
    "everyone",
    "desktop",
];

/// The same for people
pub fn in_words(risk: &str) -> &'static str {
    match risk {
        "all" => "Allows everything, including typing in other apps and seeing your screen.",
        "passwords" => "Allows reading your passwords while they’re unlocked.",
        "typing" => "Allows reading or simulating what you type and click.",
        "screen" => "Allows seeing what’s on your screen.",
        "clipboard" => "Allows reading what you’ve copied.",
        "programs" => "Allows starting, quitting or changing other programs.",
        "network" => "Allows changing what others can connect to on this computer.",
        "everyone" => "Applies to more than one program.",
        _ => "Parts of the desktop may stop working.",
    }
}

/// What could happen if a rule is new, or if it is gone
pub fn risks_of(own: &Own, is_new: bool, firewall: &Firewall) -> Vec<&'static str> {
    // One with a mistake in it does nothing.
    let Ok(rule) = firewall.check_own(own) else {
        return Vec::new();
    };
    // Not to deny something any more is as good as allowing it.
    let is_wide = own.process.contains('*') || own.profile == "app";
    if rule.allows() == is_new {
        let mut risks = risks(&rule);
        if is_wide && !risks.is_empty() {
            risks.push("everyone");
        }
        return risks;
    }
    let is_app = own.process.starts_with("app-") && own.process != "app-*";
    match is_app {
        true => Vec::new(),
        false => vec!["desktop"],
    }
}

/// What someone gets with a rule, if it allows that
pub fn risks(rule: &Rule) -> Vec<&'static str> {
    use crate::firewall::Action::*;
    if rule.is_for_all() {
        return vec!["all"];
    }
    const TYPING: [&str; 8] = [
        "keydown",
        "keyup",
        "textinput",
        "composition",
        "input",
        "change",
        "click",
        "pointerdown",
    ];
    let what = |action, names: &[&str]| rule.mentions(action, names, &[]);
    let part = |action, names: &[&str]| rule.mentions(action, &[], names);
    let is_one = |all: &[bool]| all.contains(&true);
    let mut risks = Vec::new();
    const VAULTS: [&str; 2] = ["vaults", "vault"];
    if what(Ask, &VAULTS) {
        risks.push("passwords");
    }
    // Everything that one can ask these for is no more than that.
    if rule.is_only_about(&VAULTS) {
        return risks;
    }
    if is_one(&[
        part(Tap, &TYPING),
        part(Event, &TYPING),
        part(
            Ask,
            &["text", "compose", "keydown", "keyup", "write", "type"],
        ),
        what(Make, &["ime", "keyboard", "pointer", "seat"]),
        what(Observe, &["ime"]),
    ]) {
        risks.push("typing");
    }
    if is_one(&[
        what(
            Observe,
            &[
                "view",
                "text",
                "tty",
                "text-field",
                "combo-box",
                "token-field",
                "buffer",
                "G",
            ],
        ),
        what(Make, &["virtual-screen", "screen-copy"]),
        part(
            Ask,
            &[
                "screenshot",
                "picture",
                "capture",
                "pixels",
                "color",
                "selection",
                "output",
            ],
        ),
    ]) {
        risks.push("screen");
    }
    if is_one(&[
        rule.mentions(Ask, &["clipboard", "clipboard-item", "drag"], &["paste"]),
        what(Ask, &["clipboard-history"]),
        what(Observe, &["clipboard-history"]),
        what(Make, &["drag-watcher", "hold"]),
        what(Event, &["app-actions", "menu-item"]),
    ]) {
        risks.push("clipboard");
    }
    if [Start, End, Set].into_iter().any(|action| rule.is_about(action))
        // Agents run commands.
        || what(Ask, &["agent-sessions"])
    {
        risks.push("programs");
    }
    if what(Ask, &["network-firewall"]) {
        risks.push("network");
    }
    risks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(process: &str, rule: &str) -> Own {
        Own {
            process: process.into(),
            rule: rule.into(),
            ..Own::default()
        }
    }

    #[test]
    fn mistakes_dont_take_the_rest_along() {
        let (all, trouble) = read(
            "odd = 1
            [[rule]]\nprocess = 'a'\nrule = ' deny   make ime '
            [[rule]]\nprocess = 5\nrule = 'deny all'
            [[rule]]\nprocess = 'a'\ndance = true
            [[rule]]\nprofile = 'none'\nrule = 'permit all'",
        );
        assert_eq!(all[0], own("a", "deny make ime"));
        assert_eq!(all.len(), 2);
        assert!(trouble.contains("'odd'"), "{trouble}");
        assert!(trouble.contains("rule 2"), "{trouble}");
        assert!(trouble.contains("rule 3"), "{trouble}");
        let mut firewall = Firewall::built_in();
        let problems = firewall.set_people(&all);
        assert!(problems[0].is_empty() && !problems[1].is_empty());
        // Not even that is a reason not to start.
        for broken in ["[[rule", "rule = 5", "\u{0}"] {
            let (all, trouble) = read(broken);
            assert!(all.is_empty() && !trouble.is_empty(), "{broken}");
        }
        assert_eq!(read(""), (Vec::new(), String::new()));
    }

    #[test]
    fn what_programs_send_has_no_mistakes() {
        let firewall = Firewall::built_in();
        let new = |text: &str| read_new(text, &firewall);
        let good = "[[rule]]\nprocess = 'app-*'\nrule = 'deny  make ime'\noff = true";
        let good = new(good).unwrap();
        assert_eq!(good[0].rule, "deny make ime");
        assert_eq!(new(&write(&good)).unwrap(), good);
        assert_eq!(new("").unwrap(), []);
        for bad in [
            "rule = 1",
            "log-only = true",
            "[[rule]]\nrule = 'deny all'",
            "[[rule]]\nprocess = 'a'\nprofile = 'app'\nrule = 'deny all'",
            "[[rule]]\nprocess = 'a b'\nrule = 'deny all'",
            "[[rule]]\nprofile = 'none'\nrule = 'deny all'",
            "[[rule]]\nprocess = 'a'\nrule = 'deny'",
            "[[rule]]\nprocess = 'a'\nrule = \"deny\\nall\"",
            "[[rule]]\nprocess = 'a'\nrule = 'deny make \u{202e}x'",
            "[[rule]]\nprocess = 'a'\nrule = 'deny all'\nprogram = 'x'",
            "[[rule]]\nprocess = 'a'\nrule = 'deny all'\nis-off = true",
        ] {
            assert!(new(bad).is_err(), "{bad}");
        }
        let many = "[[rule]]\nprocess = 'a'\nrule = 'deny all'\n".repeat(MOST + 1);
        assert!(new(&many).is_err());
        assert_eq!(read(&many).0.len(), MOST);
    }

    #[test]
    fn what_is_different() {
        let firewall = Firewall::built_in();
        let difference = |old: &[Own], new: &[Own]| Difference::of(old, new, &firewall);
        let a = own("app-a", "deny make notification");
        let b = own("app-b", "allow ask vaults?*");
        let all = [a.clone(), b.clone()];
        assert!(difference(&all, &all).is_empty());
        let moved = difference(&all, &[b.clone(), a.clone()]);
        assert!(moved.is_moved && moved.added.is_empty() && !moved.is_empty());
        assert_eq!(moved.risks, ["passwords"]);
        let new = difference(&[a.clone(), a.clone()], &[a.clone(), b.clone()]);
        assert_eq!(new.added, ["app-b: allow ask vaults?*"]);
        assert_eq!(new.removed, ["app-a: deny make notification"]);
        assert!(!new.is_moved);
        assert_eq!(new.risks, ["passwords"]);
        // To turn off what forbids something is a risk, and to turn off what allows it isn't.
        let guard = own("app-a", "deny tap *!*");
        let off = |own: &Own| Own {
            off: true,
            ..own.clone()
        };
        let guarded = difference(std::slice::from_ref(&guard), &[off(&guard)]);
        assert_eq!(guarded.risks, ["typing"]);
        assert_eq!(guarded.added, ["app-a: deny tap *!* (off)"]);
        let safer = difference(std::slice::from_ref(&b), &[off(&b)]);
        assert!(safer.risks.is_empty() && !safer.is_empty());
    }

    #[test]
    fn what_is_risky() {
        let firewall = Firewall::built_in();
        for (process, rule, expected) in [
            ("app-a", "allow all", &["all"][..]),
            ("app-*", "allow all", &["all", "everyone"]),
            ("app-a", "allow tap tty!keydown", &["typing"]),
            ("app-a", "allow event *!*", &["typing", "clipboard"]),
            ("app-a", "allow event view!@typing to notes", &["typing"]),
            ("app-a", "allow make @devices", &["typing"]),
            ("app-a", "allow ask vault?entries", &["passwords"]),
            ("app-a", "allow observe @shown", &["screen"]),
            ("app-a", "allow ask capture-tool?pixels", &["screen"]),
            ("app-a", "allow start foot", &["programs"]),
            ("app-a", "allow ask network-firewall?change", &["network"]),
            ("app-a", "allow ask clipboard?paste", &["clipboard"]),
            ("app-a", "allow make notification", &[]),
            ("app-*", "allow make notification", &[]),
            ("app-a", "deny all", &[]),
            ("app-*", "deny make view", &["desktop"]),
            ("files", "deny make view", &["desktop"]),
            // It does nothing, so there is no risk.
            ("app-a", "allow dance", &[]),
        ] {
            let risks = risks_of(&own(process, rule), true, &firewall);
            assert_eq!(risks, expected, "{process}: {rule}");
        }
        let all = risks_of(&own("app-a", "allow ask *?*"), true, &firewall);
        let expected = [
            "passwords",
            "typing",
            "screen",
            "clipboard",
            "programs",
            "network",
        ];
        assert_eq!(all, expected);
    }

    #[test]
    fn files_are_kept() {
        let folder = std::env::temp_dir().join(format!("byo-people-{}", std::process::id()));
        let file = folder.join("byo-os/rules.toml");
        save(&file, &[own("a", "deny all")]).unwrap();
        save(&file, &[own("b", "deny make ime")]).unwrap();
        let of = |file: &Path| read(&std::fs::read_to_string(file).unwrap());
        assert_eq!(of(&file), (vec![own("b", "deny make ime")], String::new()));
        let old = file.with_extension("toml.old");
        assert_eq!(of(&old).0, [own("a", "deny all")]);
        std::fs::remove_dir_all(folder).unwrap();
    }
}

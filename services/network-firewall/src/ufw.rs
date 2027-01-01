//! The firewall of Ubuntu, `ufw`. Whether it is on can be read by everyone, but its rules only by root, so `pkexec` has to run it,
//! and the system asks for the password each time.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use byo_network_firewall::{Incoming, Kind, Rule, Zone, is_port};

use crate::incoming::{Change, system_program};
use byo_kit::tr;

const CONFIG: &str = "/etc/ufw/ufw.conf";
const DEFAULTS: &str = "/etc/default/ufw";
/// Files with names for the ports of some programs
const NAMES: &str = "/etc/ufw/applications.d";
/// And those of ports that every system has
const SERVICES: &str = "/etc/services";

/// Where it is, if it is installed
pub fn program() -> Option<PathBuf> {
    system_program("ufw")
}

/// Whether it is on
pub fn is_on() -> bool {
    let text = fs::read_to_string(CONFIG).unwrap_or_default();
    setting(&text, "ENABLED").eq_ignore_ascii_case("yes")
}

/// A value of a file that a shell could read
fn setting<'a>(text: &'a str, name: &str) -> &'a str {
    let lines = text.lines().map(str::trim);
    let mut values = lines.filter_map(|l| l.strip_prefix(name)?.strip_prefix('='));
    values.next_back().unwrap_or_default().trim_matches('"')
}

/// The names in brackets
fn names(text: &str) -> impl Iterator<Item = &str> {
    let lines = text.lines().map(str::trim);
    lines.filter_map(|l| l.strip_prefix('[')?.strip_suffix(']'))
}

/// The first word of each line that has a port
fn services(text: &str) -> impl Iterator<Item = &str> {
    let lines = text
        .lines()
        .map(|l| l.split('#').next().unwrap_or_default());
    lines.filter_map(|l| {
        let mut words = l.split_whitespace();
        let name = words.next()?;
        is_port(words.next()?).then_some(name)
    })
}

fn all_names() -> Vec<String> {
    let files = fs::read_dir(NAMES).into_iter().flatten().flatten();
    let texts = files.filter_map(|f| fs::read_to_string(f.path()).ok());
    let mut all: Vec<String> = texts
        .flat_map(|t| names(&t).map(str::to_owned).collect::<Vec<_>>())
        .collect();
    let known = fs::read_to_string(SERVICES).unwrap_or_default();
    all.extend(services(&known).map(str::to_owned));
    all.sort_by_key(|n| n.to_lowercase());
    all.dedup();
    all
}

/// The words of a line, as a shell would see them. It has only what ufw itself writes, with names in quotes.
fn split(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    for c in line.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '\'' | '"') => {
                quote = Some(c);
                word.get_or_insert_with(String::new);
            }
            (None, c) if c.is_whitespace() => words.extend(word.take()),
            (_, c) => word.get_or_insert_with(String::new).push(c),
        }
    }
    words.extend(word);
    words
}

/// The rules in what `ufw show added` writes: the commands that they were added with
fn rules(text: &str) -> Vec<Rule> {
    let lines = text.lines().filter_map(|l| l.trim().strip_prefix("ufw "));
    lines.filter_map(rule).collect()
}

fn rule(line: &str) -> Option<Rule> {
    let words = split(line);
    let mut rest = words
        .iter()
        .map(String::as_str)
        .skip_while(|w| *w == "route");
    let action = rest.next()?;
    if !matches!(action, "allow" | "deny" | "reject" | "limit") {
        return None;
    }
    let is_forwarded = words[0] == "route";
    let rest: Vec<&str> = rest.collect();
    let (rest, comment) = match rest.iter().position(|w| *w == "comment") {
        Some(at) => (&rest[..at], rest.get(at + 1).copied().unwrap_or_default()),
        None => (rest.as_slice(), ""),
    };
    let mut label = rest.join(" ");
    if is_forwarded {
        label = tr!("Forwarded: {rule}", rule = label);
    }
    if !comment.is_empty() {
        label = format!("{label} ({comment})");
    }
    Some(Rule {
        what: line.to_owned(),
        label,
        allows: matches!(action, "allow" | "limit"),
    })
}

/// What ufw gets for a change of its rules
fn arguments(change: &Change) -> Option<Vec<String>> {
    let own = |words: &[&str]| Some(words.iter().map(|w| (*w).to_owned()).collect());
    match change {
        Change::Power(true) => own(&["--force", "enable"]),
        Change::Power(false) => own(&["disable"]),
        Change::Unlock => own(&["show", "added"]),
        // It has a colon where others have a dash.
        Change::Allow { what, .. } if is_port(what) => own(&["allow", &what.replace('-', ":")]),
        Change::Allow { what, .. } if !what.starts_with('-') => own(&["allow", what]),
        Change::Remove { what, .. } => {
            let mut words = vec!["--force".to_owned()];
            let mut rule = split(what);
            // The comment isn't a part of what it is found by.
            if let Some(at) = rule.iter().position(|w| w == "comment") {
                rule.truncate(at);
            }
            // “route delete …”, but “delete …” for all others
            if rule.first().is_some_and(|w| w == "route") {
                words.push(rule.remove(0));
            }
            words.push("delete".to_owned());
            words.extend(rule);
            Some(words)
        }
        _ => None,
    }
}

/// What it has said, as something for people. It writes `ERROR: …`, and `pkexec` ends with 126 or 127 if it wasn't allowed.
fn explain(code: Option<i32>, errors: &str) -> String {
    if matches!(code, Some(126 | 127)) {
        return tr!("An administrator password is required.").to_owned();
    }
    let mut lines = errors.lines().map(str::trim);
    let line = lines.rfind(|l| !l.is_empty());
    let line = line.unwrap_or(tr!("Unknown error"));
    line.strip_prefix("ERROR: ").unwrap_or(line).to_owned()
}

/// What is known of it. Its rules are only known once someone has entered the password.
#[derive(Default)]
pub struct Ufw {
    rules: Option<Vec<Rule>>,
}

impl Ufw {
    pub fn look(&self) -> Incoming {
        let defaults = fs::read_to_string(DEFAULTS).unwrap_or_default();
        let otherwise = match setting(&defaults, "DEFAULT_INPUT_POLICY") {
            "ACCEPT" => "allow",
            "REJECT" => "reject",
            _ => "deny",
        };
        Incoming {
            kind: Kind::Ufw,
            is_on: is_on(),
            is_locked: self.rules.is_none(),
            otherwise: otherwise.to_owned(),
            zones: vec![Zone {
                rules: self.rules.clone().unwrap_or_default(),
                ..Zone::default()
            }],
            services: all_names(),
            ..Incoming::default()
        }
    }

    pub fn change(&mut self, change: &Change) -> Result<(), String> {
        let ufw = program().ok_or(tr!("ufw isn’t installed."))?;
        let arguments = arguments(change).ok_or(tr!("ufw can’t do this."))?;
        let text = run(&ufw, &arguments)?;
        self.learn(change, &text);
        Ok(())
    }

    /// It would need the password again to read the rules, so they are changed here in the same way.
    fn learn(&mut self, change: &Change, text: &str) {
        match change {
            Change::Unlock => self.rules = Some(rules(text)),
            Change::Allow { what, .. } => {
                let what = match is_port(what) {
                    true => what.replace('-', ":"),
                    false if what.contains(' ') => format!("'{what}'"),
                    false => what.clone(),
                };
                let line = format!("allow {what}");
                if let Some(all) = &mut self.rules
                    && !all.iter().any(|r| r.what == line)
                {
                    all.extend(rule(&line));
                }
            }
            Change::Remove { what, .. } => {
                if let Some(all) = &mut self.rules {
                    all.retain(|r| r.what != *what);
                }
            }
            _ => {}
        }
    }
}

fn run(ufw: &Path, arguments: &[String]) -> Result<String, String> {
    let pkexec = system_program("pkexec");
    let pkexec = pkexec.ok_or(tr!("Your system has no way to ask for a password here."))?;
    let mut command = Command::new(pkexec);
    command.arg("--disable-internal-agent").arg(ufw);
    let output = command
        .args(arguments)
        // What it writes is read here.
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        let errors = String::from_utf8_lossy(&output.stderr);
        tracing::warn!("ufw: {}", errors.trim());
        return Err(explain(output.status.code(), &errors));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADDED: &str = "Added user rules (see 'ufw status' for running firewall):
ufw allow 22/tcp
ufw deny from 192.0.2.0/24
ufw limit 'Nginx Full' comment 'web server'
ufw route allow in on eth0 out on eth1
";

    fn allow(what: &str) -> Change {
        Change::Allow {
            zone: String::new(),
            what: what.into(),
        }
    }

    fn remove(what: &str) -> Change {
        Change::Remove {
            zone: String::new(),
            what: what.into(),
        }
    }

    #[test]
    fn settings() {
        let text = "# x\nENABLED=yes\nLOGLEVEL=low\n";
        assert_eq!(setting(text, "ENABLED"), "yes");
        assert_eq!(setting(text, "ENABLE"), "");
        assert_eq!(setting("A=\"DROP\"", "A"), "DROP");
        let all: Vec<_> = names("[OpenSSH]\ntitle=x\nports=22/tcp\n\n[Nginx Full]\n").collect();
        assert_eq!(all, ["OpenSSH", "Nginx Full"]);
        let text = "# x\n\nssh\t\t22/tcp\t# SSH\nx 1/sctp\nhttp 80/tcp www\n";
        assert_eq!(services(text).collect::<Vec<_>>(), ["ssh", "http"]);
    }

    #[test]
    fn what_was_added() {
        let all = rules(ADDED);
        let all: Vec<_> = all.iter().map(|r| (&*r.label, r.allows)).collect();
        assert_eq!(
            all,
            [
                ("22/tcp", true),
                ("from 192.0.2.0/24", false),
                ("Nginx Full (web server)", true),
                ("Forwarded: in on eth0 out on eth1", true),
            ]
        );
        assert!(rules("Added user rules:\n(None)\n").is_empty());
    }

    #[test]
    fn commands() {
        let of = |change: &Change| arguments(change).unwrap().join("|");
        assert_eq!(of(&allow("8080/tcp")), "allow|8080/tcp");
        assert_eq!(of(&allow("1000-2000/udp")), "allow|1000:2000/udp");
        assert_eq!(of(&allow("Nginx Full")), "allow|Nginx Full");
        assert_eq!(arguments(&allow("--force")), None);
        let all = rules(ADDED);
        assert_eq!(
            of(&remove(&all[1].what)),
            "--force|delete|deny|from|192.0.2.0/24"
        );
        assert_eq!(of(&remove(&all[2].what)), "--force|delete|limit|Nginx Full");
        assert_eq!(
            of(&remove(&all[3].what)),
            "--force|route|delete|allow|in|on|eth0|out|on|eth1"
        );
        assert_eq!(arguments(&Change::Zone("public".into())), None);
    }

    #[test]
    fn learning_from_changes() {
        let mut ufw = Ufw::default();
        // Nobody has seen the others yet, so they aren't shown.
        ufw.learn(&allow("80/tcp"), "");
        assert_eq!(ufw.rules, None);
        ufw.learn(&Change::Unlock, ADDED);
        for what in ["80/tcp", "80/tcp", "1-9/tcp", "Nginx HTTP", "OpenSSH-x"] {
            ufw.learn(&allow(what), "");
        }
        let all = ufw.rules.clone().unwrap();
        let new: Vec<_> = all[4..].iter().map(|r| &*r.what).collect();
        assert_eq!(
            new,
            [
                "allow 80/tcp",
                "allow 1:9/tcp",
                "allow 'Nginx HTTP'",
                "allow OpenSSH-x"
            ]
        );
        ufw.learn(&remove("allow 80/tcp"), "");
        assert_eq!(ufw.rules.unwrap().len(), 7);
    }

    #[test]
    fn errors() {
        let text = "ERROR: Could not find a profile matching 'x'\n";
        assert_eq!(
            explain(Some(1), text),
            "Could not find a profile matching 'x'"
        );
        assert!(explain(Some(126), "Error executing").contains("password"));
        assert_eq!(explain(None, ""), "Unknown error");
    }
}

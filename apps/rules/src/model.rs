//! Which programs and profiles there are, and which rules each has, in the order in which they count.

use std::collections::BTreeSet;

use byo_orchestrator::firewall::fits;
use byo_orchestrator::people::Own;
use byo_orchestrator::report::{Report, Runs};

use crate::words::{Pieces, separator};

/// A program, with all processes that it has
#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    /// What rules for it have as `process`
    pub key: String,
    /// The names of its processes
    pub processes: Vec<String>,
    /// One of them, which runs if any does
    pub runs: Runs,
}

pub fn programs(report: &Report) -> Vec<Program> {
    let mut all: Vec<Program> = Vec::new();
    for runs in &report.program {
        let key = match runs.app.as_str() {
            "" => &runs.name,
            app => app,
        };
        match all.iter_mut().find(|p| p.key == *key) {
            Some(program) => {
                program.processes.push(runs.name.clone());
                if runs.is_running && !program.runs.is_running {
                    program.runs = runs.clone();
                }
            }
            None => all.push(Program {
                key: key.to_owned(),
                processes: vec![runs.name.clone()],
                runs: runs.clone(),
            }),
        }
    }
    all.sort_by(|a, b| a.key.cmp(&b.key));
    all
}

impl Program {
    pub fn has(&self, process: &str) -> bool {
        self.key == process || self.processes.iter().any(|p| p == process)
    }

    fn fits(&self, pattern: &str) -> bool {
        let mut names = self.processes.iter().chain([&self.key]);
        !pattern.is_empty() && names.any(|n| fits(pattern, n))
    }

    /// An empty rule for it. Another program by the same name shouldn't get what it allows.
    pub fn own(&self) -> Own {
        Own {
            process: self.key.clone(),
            program: self.runs.program.clone(),
            ..Own::default()
        }
    }
}

/// Where rules are from
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    /// Those of people for a program
    Yours,
    /// The same for a profile
    YoursFor(String),
    /// Those that `system.toml` has for the program
    Program,
    Profile(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub rule: String,
    /// Which one of people it is
    pub own: Option<usize>,
    /// Whether it does something here
    pub counts: bool,
}

pub type Group = (Source, Vec<Line>);

fn others(rules: &[String]) -> Vec<Line> {
    let lines = rules.iter().map(|rule| Line {
        // There can be several spaces, for columns.
        rule: rule.split_whitespace().collect::<Vec<_>>().join(" "),
        own: None,
        counts: true,
    });
    lines.collect()
}

/// Those of people that are for something, in order
fn owns(all: &[Own], is_for: impl Fn(&Own) -> bool, counts: impl Fn(&Own) -> bool) -> Vec<Line> {
    let all = all.iter().enumerate().filter(|(_, own)| is_for(own));
    let lines = all.map(|(i, own)| Line {
        rule: own.rule.clone(),
        own: Some(i),
        counts: !own.off && counts(own),
    });
    lines.collect()
}

/// The first one that fits counts for whoever reads this from above. The orchestrator has them the other way
/// around.
fn from_above(mut groups: Vec<Group>) -> Vec<Group> {
    groups.retain(|(_, lines)| !lines.is_empty());
    groups.reverse();
    groups.iter_mut().for_each(|(_, lines)| lines.reverse());
    groups
}

fn of_profile(report: &Report, all: &[Own], name: &str, is_kept: bool) -> [Group; 2] {
    let profile = report.profile.iter().find(|p| p.name == name);
    let rules = profile.map_or(&[][..], |p| &p.rules);
    let counts = |own: &Own| !is_kept || Pieces::read(&own.rule).allows;
    [
        (Source::Profile(name.to_owned()), others(rules)),
        (
            Source::YoursFor(name.to_owned()),
            owns(all, |own| own.profile == name, counts),
        ),
    ]
}

/// All rules of a program, those that count more first
pub fn rules_of(report: &Report, all: &[Own], program: &Program) -> Vec<Group> {
    let runs = &program.runs;
    let names = runs.profiles.iter();
    let mut groups: Vec<Group> = names
        .flat_map(|name| of_profile(report, all, name, runs.is_kept))
        .collect();
    groups.push((Source::Program, others(&runs.rules)));
    let counts = |own: &Own| match Pieces::read(&own.rule).allows {
        true => own.program.is_empty() || own.program == runs.program,
        false => !runs.is_kept,
    };
    let is_for = |own: &Own| program.fits(&own.process);
    groups.push((Source::Yours, owns(all, is_for, counts)));
    from_above(groups)
}

/// The same for a profile
pub fn rules_in(report: &Report, all: &[Own], profile: &str) -> Vec<Group> {
    from_above(of_profile(report, all, profile, false).into())
}

/// Have a rule count more than the next one above it, or less than the one below. `None` if there is none.
pub fn neighbor(groups: &[Group], at: usize, is_up: bool) -> Option<usize> {
    let is_it = |l: &Line| l.own == Some(at);
    let lines = &groups.iter().find(|(_, lines)| lines.iter().any(is_it))?.1;
    let place = lines.iter().position(is_it)?;
    let other = if is_up {
        place.checked_sub(1)?
    } else {
        place + 1
    };
    lines.get(other)?.own
}

/// Names that make sense in rules, the usual ones first
#[derive(Debug, Default)]
pub struct Names {
    pub types: Vec<String>,
    pub events: Vec<String>,
    pub requests: Vec<String>,
    pub programs: Vec<String>,
}

const TYPES: &str = "view,text,window,button,clipboard,notification";
const EVENTS: &str = "click,keydown,keyup,textinput,focus,scroll,press,change,input,activate,close";
const REQUESTS: &str = "measure,paste,screenshot,frame,focus,launch,open,quit";

impl Names {
    pub fn of(report: &Report, programs: &[Program]) -> Self {
        let mut types: BTreeSet<&str> = report.types.iter().map(String::as_str).collect();
        let (mut events, mut requests) = (BTreeSet::new(), BTreeSet::new());
        let rules = report.profile.iter().flat_map(|p| &p.rules);
        for rule in rules.chain(report.program.iter().flat_map(|p| &p.rules)) {
            let pieces = Pieces::read(rule);
            let parts = match separator(pieces.action) {
                Some('!') => Some(&mut events),
                Some(_) => Some(&mut requests),
                None => None,
            };
            parts
                .into_iter()
                .for_each(|p| p.extend(pieces.part.split(',')));
            if !matches!(pieces.action, "start" | "end" | "set" | "all") {
                types.extend(pieces.what.split(','));
            }
        }
        let sets = report.sets.keys().map(|s| format!("@{s}"));
        let all = |usual: &str, others: BTreeSet<&str>| {
            let mut all: Vec<String> = usual.split(',').map(str::to_owned).collect();
            let is_name = |n: &&str| !n.is_empty() && !n.contains(['*', '@']);
            for name in others.into_iter().filter(is_name) {
                if !all.iter().any(|n| n == name) {
                    all.push(name.to_owned());
                }
            }
            all
        };
        let mut types = all(TYPES, types);
        types.extend(sets.clone());
        let mut events = all(EVENTS, events);
        events.extend(sets);
        Self {
            types,
            events,
            requests: all(REQUESTS, requests),
            programs: programs.iter().map(|p| p.key.clone()).collect(),
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const REPORT: &str = r#"
revision = 4
file = "/home/ana/.config/byo-os/rules.toml"
types = ["view", "org.x.Map"]
mistakes = ["", "", "", ""]
[sets]
typing = "keydown,keyup"
[[rule]]
process = "app-notes"
rule = "allow tap view!keydown"
program = "/usr/bin/notes"
[[rule]]
process = "app-*"
rule = "deny make notification"
[[rule]]
profile = "app"
rule = "deny ask *?paste"
[[rule]]
process = "panel"
rule = "deny make view"
off = true
[[program]]
name = "app-notes"
app = "app-notes"
program = "/usr/bin/notes"
profiles = ["app"]
[[program]]
name = "app-notes-2"
app = "app-notes"
program = "/usr/bin/notes"
is-running = true
profiles = ["app"]
[[program]]
name = "panel"
is-running = true
is-configured = true
is-ours = true
is-kept = true
profiles = ["app", "screen"]
matched = ["screen"]
rules = ["allow   end *"]
[[profile]]
name = "app"
rules = ["allow make *", "deny  event *!@typing"]
[[profile]]
name = "screen"
rules = ["allow observe view,text"]
"#;

    fn texts(groups: &[Group]) -> Vec<&str> {
        let lines = groups.iter().flat_map(|(_, lines)| lines);
        lines.map(|l| l.rule.as_str()).collect()
    }

    #[test]
    fn what_counts_more_comes_first() {
        let report = Report::read(REPORT).unwrap();
        let programs = programs(&report);
        let keys: Vec<_> = programs.iter().map(|p| p.key.as_str()).collect();
        assert_eq!(keys, ["app-notes", "panel"]);
        assert!(programs[0].runs.is_running && programs[0].has("app-notes-2"));
        let groups = rules_of(&report, &report.rule, &programs[0]);
        assert_eq!(
            texts(&groups),
            [
                "deny make notification",
                "allow tap view!keydown",
                "deny ask *?paste",
                "deny event *!@typing",
                "allow make *",
            ]
        );
        assert_eq!(groups[1].0, Source::YoursFor("app".into()));
        assert_eq!(neighbor(&groups, 0, true), Some(1));
        assert_eq!(neighbor(&groups, 0, false), None);
        assert_eq!(neighbor(&groups, 2, true), None);
        // The panel keeps what it needs.
        let groups = rules_of(&report, &report.rule, &programs[1]);
        assert_eq!(groups[0].0, Source::Yours);
        assert!(groups[0].1.iter().all(|l| !l.counts));
        assert_eq!(
            groups[1],
            (Source::Program, others(&["allow end *".into()]))
        );
        assert!(!groups.last().unwrap().1.is_empty());
        let groups = rules_in(&report, &report.rule, "app");
        assert_eq!(texts(&groups)[0], "deny ask *?paste");
    }

    #[test]
    fn another_program_by_that_name() {
        let mut report = Report::read(REPORT).unwrap();
        report.rule[0].program = "/tmp/notes".into();
        let programs = programs(&report);
        let groups = rules_of(&report, &report.rule, &programs[0]);
        assert!(!groups[0].1[1].counts);
    }

    #[test]
    fn names() {
        let report = Report::read(REPORT).unwrap();
        let names = Names::of(&report, &programs(&report));
        assert_eq!(names.types[0], "view");
        for name in ["org.x.Map", "@typing"] {
            assert!(names.types.iter().any(|n| n == name), "{name}");
        }
        assert!(!names.types.iter().any(|n| n == "*"));
        assert_eq!(names.programs, ["app-notes", "panel"]);
    }
}

//! What people have chosen to see, and what they have used last.

use std::path::{Path, PathBuf};

use crate::content::Content;
use crate::target::{Does, Target};

/// How many of the last ones come first. With more, nothing would have a place of its own any more.
const FIRST: usize = 3;

/// How many are remembered
const MOST: usize = 24;

/// How many people there are at the top
const PEOPLE: usize = 8;

#[derive(Debug, Clone, PartialEq)]
pub struct Person {
    pub name: String,
    pub address: String,
}

/// What the domain `share` of the settings says. All are IDs of targets.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Choices {
    pub order: Vec<String>,
    pub hidden: Vec<String>,
    /// Those that are only there if someone wants them
    pub shown: Vec<String>,
    /// What was used last isn't at the front.
    pub keeps_order: bool,
}

impl Choices {
    pub fn is_on(&self, target: &Target) -> bool {
        let is_in = |list: &[String]| list.contains(&target.id);
        !is_in(&self.hidden) && (!target.is_off || is_in(&self.shown))
    }

    pub fn turn(&mut self, target: &Target, is_on: bool) {
        self.hidden.retain(|id| *id != target.id);
        self.shown.retain(|id| *id != target.id);
        match (is_on, target.is_off) {
            (false, false) => self.hidden.push(target.id.clone()),
            (true, true) => self.shown.push(target.id.clone()),
            _ => {}
        }
    }

    /// As people have put them. All others come after that, ours first, by their names.
    pub fn sort(&self, targets: &mut [Target]) {
        let place = |id: &String| self.order.iter().position(|o| o == id);
        targets.sort_by_cached_key(|t| {
            let is_other = !matches!(t.does, Does::Share(_));
            // Actions are in the right order already.
            let name = match t.is_action() {
                true => String::new(),
                false => t.name.to_lowercase(),
            };
            (place(&t.id).unwrap_or(usize::MAX), is_other, name)
        });
    }

    /// Those that can take something, with the last ones that were used in front
    pub fn offer(&self, targets: &[Target], content: &Content, recent: &Recent) -> Vec<Target> {
        let fits = targets.iter().filter(|t| self.is_on(t) && t.takes(content));
        let mut fits: Vec<Target> = fits.cloned().collect();
        self.sort(&mut fits);
        if !self.keeps_order {
            let used = recent.targets.iter();
            let used = used.filter_map(|id| fits.iter().position(|t| t.id == *id));
            let used: Vec<usize> = used.take(FIRST).collect();
            let used: Vec<Target> = used.iter().map(|at| fits[*at].clone()).collect();
            fits.retain(|t| !used.contains(t));
            fits.splice(0..0, used);
        }
        fits
    }
}

/// Lists in settings have an entry in each line.
pub fn read_list(value: &str) -> Vec<String> {
    let lines = value.lines().filter(|l| !l.is_empty());
    lines.map(str::to_owned).collect()
}

/// What was used last comes first. It is in a file that only this user can read, as it says who someone writes to.
#[derive(Debug, Default)]
pub struct Recent {
    file: Option<PathBuf>,
    pub targets: Vec<String>,
    pub people: Vec<Person>,
}

impl Recent {
    pub fn load(file: PathBuf) -> Self {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let mut recent = Self::parse(&text);
        recent.file = Some(file);
        recent
    }

    pub fn parse(text: &str) -> Self {
        let mut recent = Self::default();
        for line in text.lines() {
            let mut parts = line.split('\t');
            match (parts.next(), parts.next(), parts.next()) {
                (Some("target"), Some(id), None) => recent.targets.push(id.to_owned()),
                (Some("person"), Some(address), Some(name)) => recent.people.push(Person {
                    name: name.to_owned(),
                    address: address.to_owned(),
                }),
                _ => {}
            }
        }
        recent
    }

    fn write(&self) -> String {
        let targets = self.targets.iter().map(|id| format!("target\t{id}\n"));
        let people = self.people.iter();
        let people = people.map(|p| format!("person\t{}\t{}\n", p.address, p.name));
        targets.chain(people).collect()
    }

    fn save(&self) {
        let Some(file) = &self.file else {
            return;
        };
        if let Err(e) = write_private(file, &self.write()) {
            tracing::warn!("can't write {}: {e}", file.display());
        }
    }

    pub fn use_target(&mut self, id: &str) {
        self.targets.retain(|t| t != id);
        self.targets.insert(0, id.to_owned());
        self.targets.truncate(MOST);
        self.save();
    }

    pub fn use_person(&mut self, person: &Person) {
        let clean = |text: &str| text.replace(|c: char| c.is_control(), " ");
        let person = Person {
            name: clean(&person.name),
            address: clean(&person.address),
        };
        self.people.retain(|p| p.address != person.address);
        self.people.insert(0, person);
        self.people.truncate(PEOPLE);
        self.save();
    }
}

/// Replace a file, so that nobody ever sees half of it.
fn write_private(file: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let new = file.with_extension("new");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true).mode(0o600);
    let mut out = options.open(&new)?;
    out.write_all(text.as_bytes())?;
    out.sync_all()?;
    std::fs::rename(new, file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(id: &str, is_off: bool) -> Target {
        Target {
            id: id.into(),
            name: id.rsplit(':').next().unwrap().into(),
            icon: String::new(),
            types: vec!["text/plain".into()],
            is_off,
            does: match id.starts_with("app:") {
                true => Does::Share(id.into()),
                false => Does::Mail,
            },
        }
    }

    #[test]
    fn order() {
        let content = Content {
            text: Some("x".into()),
            ..Content::default()
        };
        let all = [
            target("file:a", false),
            target("app:z", false),
            target("app:b", false),
            target("file:off", true),
        ];
        let mut choices = Choices::default();
        let mut recent = Recent::default();
        let ids = |choices: &Choices, recent: &Recent| {
            let offered = choices.offer(&all, &content, recent);
            offered.iter().map(|t| t.id.clone()).collect::<Vec<_>>()
        };
        assert_eq!(ids(&choices, &recent), ["app:b", "app:z", "file:a"]);
        recent.use_target("file:a");
        recent.use_target("file:gone");
        assert_eq!(ids(&choices, &recent), ["file:a", "app:b", "app:z"]);
        choices.order = vec!["app:z".into()];
        choices.keeps_order = true;
        assert_eq!(ids(&choices, &recent), ["app:z", "app:b", "file:a"]);
        choices.turn(&all[3], true);
        choices.turn(&all[1], false);
        assert_eq!(ids(&choices, &recent), ["app:b", "file:a", "file:off"]);
        choices.turn(&all[3], false);
        choices.turn(&all[1], true);
        assert!(choices.hidden.is_empty() && choices.shown.is_empty());
    }

    #[test]
    fn what_was_used() {
        let mut recent = Recent::default();
        for (name, address) in [
            ("Ana", "a@x.org"),
            ("Bo\tLund", "b@x.org"),
            ("A", "a@x.org"),
        ] {
            recent.use_person(&Person {
                name: name.into(),
                address: address.into(),
            });
        }
        recent.use_target("app:x");
        let again = Recent::parse(&recent.write());
        assert_eq!(again.targets, ["app:x"]);
        let names: Vec<_> = again.people.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["A", "Bo Lund"]);
    }
}

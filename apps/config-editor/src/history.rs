//! Undoing changes. Others can change the same files, and what they did shouldn't be lost with that.

use toml_edit::{DocumentMut, Value};

use crate::domain::{Path, parse, value_at};
use crate::value::written;

/// How many changes can be undone
const MOST: usize = 200;

/// A change of one file: what was in it, and what is in it after that
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub domain: String,
    /// The keys that it was about
    pub paths: Vec<Path>,
    pub before: String,
    pub after: String,
}

impl Step {
    /// If it was about the whole file, without paths, these are all keys that are different.
    pub fn new(domain: &str, paths: Vec<Path>, before: &str, after: &str) -> Self {
        let paths = match paths.is_empty() {
            true => differences(before, after),
            false => paths,
        };
        Self {
            domain: domain.to_owned(),
            paths,
            before: before.to_owned(),
            after: after.to_owned(),
        }
    }

    /// The opposite of it
    fn reversed(&self) -> Self {
        Self {
            before: self.after.clone(),
            after: self.before.clone(),
            ..self.clone()
        }
    }

    /// What to do key by key, if someone has changed something else in the file since then
    pub fn edits(&self) -> Vec<(Path, Option<Value>)> {
        let after = parse(&self.after);
        let edit = |path: &Path| (path.clone(), value_at(&after, path));
        let mut all: Vec<_> = self.paths.iter().map(edit).collect();
        // A key may have to go before another can have its name.
        all.sort_by_key(|(_, value)| value.is_some());
        all
    }
}

fn differences(before: &str, after: &str) -> Vec<Path> {
    let (before, after) = (parse(before), parse(after));
    let names = before.iter().chain(after.iter()).map(|(name, _)| name);
    let mut names: Vec<&str> = names.collect();
    names.sort_unstable();
    names.dedup();
    let show = |document: &DocumentMut, name: &str| {
        let value = value_at(document, &[name.to_owned()]);
        value.map(|v| written(&v))
    };
    names.retain(|n| show(&before, n) != show(&after, n));
    names.into_iter().map(|n| vec![n.to_owned()]).collect()
}

#[derive(Default)]
pub struct History {
    done: Vec<Step>,
    undone: Vec<Step>,
}

impl History {
    pub fn add(&mut self, step: Step) {
        if step.before == step.after {
            return;
        }
        self.undone.clear();
        self.done.push(step);
        if self.done.len() > MOST {
            self.done.remove(0);
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.done.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    /// What to do to undo the last one
    pub fn undo(&mut self) -> Option<Step> {
        let step = self.done.pop()?;
        let reversed = step.reversed();
        self.undone.push(step);
        Some(reversed)
    }

    pub fn redo(&mut self) -> Option<Step> {
        let step = self.undone.pop()?;
        self.done.push(step.clone());
        Some(step)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::show_path;

    fn step(before: &str, after: &str) -> Step {
        Step::new("dock", Vec::new(), before, after)
    }

    #[test]
    fn back_and_forth() {
        let mut history = History::default();
        assert!(history.undo().is_none() && !history.can_undo());
        history.add(step("", "a = 1\n"));
        history.add(step("a = 1\n", "a = 1\n"));
        history.add(step("a = 1\n", "a = 2\n"));
        let back = history.undo().unwrap();
        assert_eq!((&*back.before, &*back.after), ("a = 2\n", "a = 1\n"));
        assert_eq!(history.undo().unwrap().after, "");
        assert!(!history.can_undo());
        assert_eq!(history.redo().unwrap().after, "a = 1\n");
        assert!(history.can_undo() && history.can_redo());
        // Something new takes the place of what was undone.
        history.add(step("a = 1\n", "b = 1\n"));
        assert!(!history.can_redo());
    }

    #[test]
    fn single_keys() {
        let show = |step: &Step| {
            let edits = step.edits().into_iter().map(|(path, value)| {
                let value = value.map(|v| written(&v));
                format!("{}={}", show_path(&path), value.unwrap_or_default())
            });
            edits.collect::<Vec<_>>().join(" ")
        };
        let all = step("a = 1\nb = 2\nc = 3\n", "a = 1 # one\nc = 4\nd = 5\n");
        assert_eq!(show(&all), "b= c=4 d=5");
        assert_eq!(show(&all.reversed()), "d= b=2 c=3");
        let path = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Path>();
        let paths = vec![path(&["t", "new"]), path(&["t", "old"])];
        let renamed = Step::new("dock", paths, "t = { old = 1 }\n", "t = { new = 1 }\n");
        assert_eq!(show(&renamed), "t.old= t.new=1");
    }
}

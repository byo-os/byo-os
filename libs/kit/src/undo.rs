//! Taking back changes of files that other programs can change, too, such as those that synchronize calendars.

use crate::tr;
use std::io;
use std::path::PathBuf;

/// How many changes can be undone
const MOST: usize = 50;

/// What files were like before a change, in the order of the changes. Those that weren't there have nothing.
pub type Before = Vec<(PathBuf, Option<Vec<u8>>)>;

struct Step {
    before: Before,
    /// What we have left in them
    after: Before,
}

impl Step {
    fn new(before: Before) -> Self {
        let mut after = Before::new();
        for (path, _) in &before {
            if !after.iter().any(|(p, _)| p == path) {
                after.push((path.clone(), std::fs::read(path).ok()));
            }
        }
        Self { before, after }
    }
}

#[derive(Default)]
pub struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
}

impl History {
    /// Something was changed just now.
    pub fn add(&mut self, before: Before) {
        if before.is_empty() {
            return;
        }
        self.undo.push(Step::new(before));
        self.redo.clear();
        if self.undo.len() > MOST {
            self.undo.remove(0);
        }
    }

    /// Forget what would bring back an older state of files that have changed since.
    pub fn forget(&mut self, changed: &Before) {
        let is_same = |step: &Step| {
            let mut paths = step.before.iter().map(|(p, _)| p);
            paths.any(|p| changed.iter().any(|c| c.0 == *p))
        };
        self.undo.retain(|step| !is_same(step));
        self.redo.retain(|step| !is_same(step));
    }

    /// Undo or redo a change. `restore` has files be as they were, and returns what they were like until then.
    pub fn take_back(
        &mut self,
        is_redo: bool,
        restore: impl FnOnce(Before) -> io::Result<Before>,
    ) -> io::Result<()> {
        let (from, to) = match is_redo {
            true => (&mut self.redo, &mut self.undo),
            false => (&mut self.undo, &mut self.redo),
        };
        let Some(step) = from.pop() else {
            return Err(io::Error::other(tr!("There’s nothing to undo.")));
        };
        let is_other = |(path, was): &(PathBuf, Option<Vec<u8>>)| std::fs::read(path).ok() != *was;
        if step.after.iter().any(is_other) {
            return Err(io::Error::other(tr!(
                "Another program has changed this since, so it can’t be undone."
            )));
        }
        to.push(Step::new(restore(step.before)?));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn restore(before: Before) -> io::Result<Before> {
        let mut now = Before::new();
        for (path, content) in before.into_iter().rev() {
            now.push((path.clone(), fs::read(&path).ok()));
            match content {
                Some(content) => fs::write(path, content)?,
                None => fs::remove_file(path)?,
            }
        }
        Ok(now)
    }

    #[test]
    fn what_others_have_changed_stays() {
        let file = std::env::temp_dir().join(format!("byo-undo-{}", std::process::id()));
        let _ = fs::remove_file(&file);
        let mut history = History::default();
        let change = |history: &mut History, text: &str| {
            let before = vec![(file.clone(), fs::read(&file).ok())];
            fs::write(&file, text).unwrap();
            history.add(before);
        };
        let read = || fs::read_to_string(&file).unwrap_or_default();
        change(&mut history, "one");
        change(&mut history, "two");
        history.take_back(false, restore).unwrap();
        assert_eq!(read(), "one");
        history.take_back(false, restore).unwrap();
        assert!(!file.exists());
        history.take_back(true, restore).unwrap();
        history.take_back(true, restore).unwrap();
        assert_eq!(read(), "two");
        assert!(history.take_back(true, restore).is_err());

        fs::write(&file, "theirs").unwrap();
        assert!(history.take_back(false, restore).is_err());
        assert_eq!(read(), "theirs");
        fs::remove_file(file).unwrap();
    }
}

//! The rules as someone has changed them, which don't count before they are applied.

use byo_orchestrator::people::Own;

#[derive(Debug, Default)]
pub struct Draft {
    /// Those that count now
    base: Vec<Own>,
    rules: Vec<Own>,
    past: Vec<Vec<Own>>,
    future: Vec<Vec<Own>>,
}

impl Draft {
    pub fn rules(&self) -> &[Own] {
        &self.rules
    }

    pub fn is_changed(&self) -> bool {
        self.rules != self.base
    }

    /// These count now. What someone has changed stays as it is.
    pub fn have(&mut self, base: Vec<Own>) {
        if !self.is_changed() && self.rules != base {
            // Steps back would lead to something else than what was there.
            *self = Self {
                rules: base.clone(),
                ..Self::default()
            };
        }
        self.base = base;
    }

    /// Change it, as one step
    pub fn change(&mut self, f: impl FnOnce(&mut Vec<Own>)) {
        let old = self.rules.clone();
        f(&mut self.rules);
        if self.rules != old {
            self.past.push(old);
            self.future.clear();
        }
    }

    /// Have the rules again that count now. That can be undone as well.
    pub fn revert(&mut self) {
        let base = self.base.clone();
        self.change(|rules| *rules = base);
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    pub fn undo(&mut self) {
        if let Some(old) = self.past.pop() {
            self.future.push(std::mem::replace(&mut self.rules, old));
        }
    }

    pub fn redo(&mut self) {
        if let Some(new) = self.future.pop() {
            self.past.push(std::mem::replace(&mut self.rules, new));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(rule: &str) -> Own {
        Own {
            process: "a".into(),
            rule: rule.into(),
            ..Own::default()
        }
    }

    #[test]
    fn steps() {
        let mut draft = Draft::default();
        draft.have(vec![own("1")]);
        assert!(!draft.is_changed() && !draft.can_undo());
        draft.change(|r| r.push(own("2")));
        draft.change(|r| drop(r.remove(0)));
        // Nothing has changed.
        draft.change(|_| ());
        assert_eq!(draft.rules(), [own("2")]);
        draft.undo();
        assert_eq!(draft.rules(), [own("1"), own("2")]);
        draft.undo();
        assert!(!draft.is_changed() && !draft.can_undo());
        draft.redo();
        draft.redo();
        assert_eq!(draft.rules(), [own("2")]);
        draft.revert();
        assert!(!draft.is_changed());
        draft.undo();
        assert_eq!(draft.rules(), [own("2")]);
    }

    #[test]
    fn what_counts_changes() {
        let mut draft = Draft::default();
        draft.have(vec![own("1")]);
        draft.change(|r| r.push(own("2")));
        draft.have(vec![own("3")]);
        assert_eq!(draft.rules().len(), 2);
        // It is saved.
        draft.have(vec![own("1"), own("2")]);
        assert!(!draft.is_changed());
        draft.have(vec![own("3")]);
        assert_eq!(draft.rules(), [own("3")]);
        assert!(!draft.can_undo());
    }
}

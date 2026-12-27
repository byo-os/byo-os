//! What programs weren't allowed to do lately, for those who look at it. What they were allowed to do is
//! only written down while someone wants to see that, as it is a lot.
//!
//! The same thing again only counts up, so that a program that tries all the time doesn't fill it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::firewall::Action;

/// How many different things are kept
const MOST: usize = 500;

/// How much of a name is kept. Programs can choose most of them.
const LONGEST: usize = 200;

/// Something that a program has done, or wanted to
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Entry {
    /// It gets a new one each time, so what is new has a higher one than what one knows.
    pub number: u64,
    pub process: String,
    pub action: String,
    pub what: String,
    pub part: String,
    /// Whose object it was about
    pub of: String,
    /// The rules allow it.
    pub allowed: bool,
    /// They don't, but it was done anyway, because of `log-only`.
    pub log_only: bool,
    pub count: u64,
    /// When it was last, in seconds since 1970
    pub at: i64,
}

impl Entry {
    fn is_about(&self, other: &Self) -> bool {
        let key = |e: &Self| (e.allowed, e.log_only);
        key(self) == key(other)
            && self.process == other.process
            && self.action == other.action
            && self.what == other.what
            && self.part == other.part
            && self.of == other.of
    }

    /// The narrowest rule that allows it. `None` if a rule can't say exactly that.
    pub fn rule(&self) -> Option<String> {
        let is_plain = |name: &str| {
            let is_odd = |c: char| c.is_whitespace() || matches!(c, ',' | '*' | '@' | '!' | '?');
            !name.is_empty() && !name.contains(is_odd)
        };
        let action = Action::named(&self.action)?;
        let mut rule = format!("allow {} {}", self.action, self.what);
        if !is_plain(&self.what) {
            return None;
        }
        if let Some(separator) = action.separator() {
            if !is_plain(&self.part) {
                return None;
            }
            rule.push(separator);
            rule += &self.part;
        }
        if matches!(action, Action::Event | Action::Ask) && is_plain(&self.of) {
            rule += " to ";
            rule += &self.of;
        }
        Some(rule)
    }
}

/// Several of them, as they are sent
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entries {
    pub entry: Vec<Entry>,
}

impl Entries {
    pub fn read(content: &str) -> Result<Self, String> {
        toml::from_str(content).map_err(|e| e.message().to_owned())
    }
}

#[derive(Debug, Default)]
struct Inner {
    entries: Vec<Entry>,
    last: u64,
}

#[derive(Debug, Default)]
pub struct Journal {
    inner: Mutex<Inner>,
    wants_allowed: AtomicBool,
}

fn start(name: &str) -> String {
    name.chars().take(LONGEST).collect()
}

impl Journal {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether someone looks at what was allowed, too
    pub fn want_allowed(&self, is_wanted: bool) {
        self.wants_allowed.store(is_wanted, Ordering::Relaxed);
    }

    pub fn wants_allowed(&self) -> bool {
        self.wants_allowed.load(Ordering::Relaxed)
    }

    /// Write something down. `is_let_through` is for what is only in the log.
    #[allow(clippy::too_many_arguments)]
    pub fn note(
        &self,
        process: &str,
        action: Action,
        what: &str,
        part: &str,
        of: &str,
        is_allowed: bool,
        is_let_through: bool,
    ) {
        let mut entry = Entry {
            number: 0,
            process: start(process),
            action: action.name().to_owned(),
            what: start(what),
            part: start(part),
            of: start(of),
            allowed: is_allowed,
            log_only: is_let_through,
            count: 1,
            at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |s| s.as_secs() as i64),
        };
        let mut inner = self.lock();
        inner.last += 1;
        entry.number = inner.last;
        let old = inner.entries.iter().position(|e| e.is_about(&entry));
        // Those that were there last are at the end.
        if let Some(old) = old.map(|at| inner.entries.remove(at)) {
            entry.count += old.count;
        } else if inner.entries.len() >= MOST {
            inner.entries.remove(0);
        }
        inner.entries.push(entry);
    }

    /// What is new after a number, the oldest first, and the last number that there is
    pub fn after(&self, number: u64, with_allowed: bool) -> (Vec<Entry>, u64) {
        let inner = self.lock();
        let new = inner.entries.iter().filter(|e| e.number > number);
        let new = new.filter(|e| with_allowed || !e.allowed);
        (new.cloned().collect(), inner.last)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(journal: &Journal, process: &str, what: &str) {
        journal.note(process, Action::Ask, what, "list", "x", false, false);
    }

    #[test]
    fn the_same_again_only_counts() {
        let journal = Journal::default();
        note(&journal, "a", "vaults");
        note(&journal, "b", "vaults");
        note(&journal, "a", "vaults");
        let (all, last) = journal.after(0, false);
        let counts: Vec<_> = all.iter().map(|e| (&*e.process, e.count)).collect();
        assert_eq!(counts, [("b", 1), ("a", 2)]);
        assert_eq!(last, 3);
        assert!(journal.after(last, true).0.is_empty());
        // What was allowed is only for those who want it.
        journal.note("a", Action::Make, "view", "", "", true, false);
        assert!(journal.after(last, false).0.is_empty());
        assert_eq!(journal.after(last, true).0.len(), 1);
    }

    #[test]
    fn it_doesnt_grow_forever() {
        let journal = Journal::default();
        for i in 0..MOST + 10 {
            note(&journal, "a", &format!("t{i}"));
        }
        note(&journal, "a", &"x".repeat(100_000));
        let (all, _) = journal.after(0, false);
        assert_eq!(all.len(), MOST);
        assert_eq!(all[0].what, "t11");
        assert_eq!(all[MOST - 1].what.len(), LONGEST);
    }

    #[test]
    fn narrow_rules() {
        let of = |action: &str, what: &str, part: &str, of: &str| {
            let entry = Entry {
                action: action.into(),
                what: what.into(),
                part: part.into(),
                of: of.into(),
                ..Entry::default()
            };
            entry.rule()
        };
        let some = |rule: &str| Some(rule.to_owned());
        assert_eq!(
            of("event", "view", "click", "notes"),
            some("allow event view!click to notes")
        );
        assert_eq!(
            of("ask", "tty", "write", "terminal"),
            some("allow ask tty?write to terminal")
        );
        assert_eq!(
            of("tap", "view", "scroll", ""),
            some("allow tap view!scroll")
        );
        assert_eq!(of("make", "ime", "", ""), some("allow make ime"));
        // These would mean more than what was refused.
        assert_eq!(of("start", "a,b", "", ""), None);
        assert_eq!(of("start", "*", "", ""), None);
        assert_eq!(of("end", "", "", ""), None);
        assert_eq!(of("dance", "a", "", ""), None);
    }
}

//! How good something that was found is. See “What comes first” in `SEARCH.md`.

use crate::query::{Place, Query};

/// How well a name fits, from 0 to 1. Both are [`crate::words::folded`].
pub fn quality(name: &str, wanted: &str) -> f64 {
    if wanted.is_empty() {
        return 0.0;
    }
    if name == wanted {
        return 1.0;
    }
    if let Some(rest) = name.strip_prefix(wanted) {
        // Only the end that says what kind of file it is
        let is_end = rest.strip_prefix('.').is_some_and(|r| !r.contains('.'));
        return if is_end { 0.95 } else { 0.85 };
    }
    let is_start = |at: usize| !name[..at].ends_with(char::is_alphanumeric);
    let mut is_inside = false;
    for (at, _) in name.match_indices(wanted).take(16) {
        if is_start(at) {
            return 0.75;
        }
        is_inside = true;
    }
    // `br` for “budget report”
    if wanted.len() > 1 && has_initials(name, wanted) {
        return 0.6;
    }
    if is_inside { 0.4 } else { 0.0 }
}

pub fn has_initials(name: &str, wanted: &str) -> bool {
    let mut wanted = wanted.chars();
    let mut next = wanted.next();
    let mut before = ' ';
    for c in name.chars() {
        let is_first = c.is_alphanumeric() && !before.is_alphanumeric();
        before = c;
        if !is_first {
            continue;
        }
        match next {
            None => return true,
            Some(n) if n == c => next = wanted.next(),
            Some(_) => return false,
        }
    }
    next.is_none()
}

/// How well a name fits all that was asked for, and whether everything was in it
pub fn of_name(name: &str, query: &Query) -> (f64, bool) {
    if query.all.is_empty() {
        return (0.0, true);
    }
    let whole = quality(name, &query.whole);
    let mut total = 0.0;
    let mut has_all = true;
    for group in &query.all {
        let in_name = group.iter().filter(|t| t.place != Place::Person);
        let best = in_name.map(|t| quality(name, &t.plain)).fold(0.0, f64::max);
        has_all &= best > 0.0;
        total += best;
    }
    let mean = total / query.all.len() as f64;
    let parts = match (query.all.len(), has_all) {
        (1, _) => mean,
        // All words, but not one after the other
        (_, true) => mean * 0.8,
        (_, false) => mean * 0.5,
    };
    (whole.max(parts), has_all || whole > 0.0)
}

/// What is known about something that was found
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Facts {
    pub name: f64,
    /// What `bm25` says, which is below 0 if it fits
    pub words: f64,
    /// The last word isn't finished.
    pub is_vague: bool,
    /// How often it was opened, where each time counts half after 30 days
    pub used: f64,
    /// The same for having been chosen for this search
    pub picked: f64,
    /// Days since it was changed or opened
    pub age: f64,
    pub bonus: f64,
    pub depth: u32,
}

/// As `use` in the table
fn often(times: f64) -> f64 {
    ((1.0 + times.max(0.0)).log2() / 5.0).min(1.0)
}

impl Facts {
    pub fn score(&self) -> f64 {
        let words = (-self.words).max(0.0);
        let mut words = words / (1.0 + words);
        if self.is_vague {
            words /= 2.0;
        }
        100.0 * self.name
            + 30.0 * words
            + 25.0 * often(self.used)
            + 60.0 * self.picked.clamp(0.0, 1.0)
            + 10.0 * (-self.age.max(0.0) / 30.0).exp()
            + self.bonus
            - 2.0 * f64::from(self.depth.min(10))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::{Date, Weekday};

    fn query(text: &str) -> Query {
        Query::parse(text, Date::new(2026, 12, 29).unwrap(), Weekday::Monday)
    }

    #[test]
    fn names_that_fit_better() {
        let all = [
            "report",
            "report.pdf",
            "report 2.pdf",
            "my report.pdf",
            "airreports",
        ];
        let found: Vec<f64> = all.iter().map(|n| quality(n, "report")).collect();
        assert!(found.is_sorted_by(|a, b| a > b), "{found:?}");
        assert_eq!(quality("budget report 2026", "br"), 0.6);
        assert_eq!(quality("budget report", "brx"), 0.0);
        assert_eq!(quality("東京都", "京都"), 0.4);
    }

    #[test]
    fn all_words() {
        let (all, has_all) = of_name("budget report.pdf", &query("report budget"));
        assert!(has_all && all > 0.4);
        let (row, _) = of_name("budget report.pdf", &query("budget report"));
        assert!(row > all);
        let (some, has_all) = of_name("budget.pdf", &query("budget report"));
        assert!(!has_all && some < all);
        assert!(of_name("dogs.txt", &query("cats OR dogs")).1);
    }

    #[test]
    fn what_was_chosen_comes_first() {
        let exact = Facts {
            name: 1.0,
            ..Facts::default()
        };
        let picked = Facts {
            name: 0.85,
            picked: 1.0,
            ..Facts::default()
        };
        assert!(picked.score() > exact.score());
        let deep = Facts { depth: 30, ..exact };
        assert_eq!(exact.score() - deep.score(), 20.0);
        let words = Facts {
            words: -100.0,
            ..Facts::default()
        };
        assert!(words.score() < exact.score());
        let vague = Facts {
            is_vague: true,
            ..words
        };
        assert!(vague.score() < words.score());
        // Whatever is in the index
        let odd = Facts {
            words: f64::INFINITY,
            used: -5.0,
            age: -3.0,
            ..Facts::default()
        };
        assert!(odd.score().is_finite());
    }
}

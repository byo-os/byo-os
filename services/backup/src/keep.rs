//! Which snapshots stay: all of the last day, one for each hour, then one for each day of a month, and one for each week before
//! that.
//!
//! restic could do this by itself, but only goes by its newest snapshot. If the clock was wrong for that one, it would forget most
//! of what there is.

use std::collections::BTreeSet;

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;
const WEEK: i64 = 7 * DAY;
const MONTH: i64 = 31 * DAY;

/// These always stay.
pub const LEAST: usize = 3;

#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub id: String,
    /// In seconds since 1970
    pub time: i64,
    /// Only a part of all files, from the first backup
    pub is_partial: bool,
}

/// Those that aren't from the future, the newest one first
fn known(all: &[Snapshot], now: i64) -> Vec<&Snapshot> {
    let mut known: Vec<_> = all.iter().filter(|s| s.time <= now + HOUR).collect();
    known.sort_by(|a, b| (b.time, &b.id).cmp(&(a.time, &a.id)));
    known
}

/// The IDs of those that nobody needs any more
pub fn forget(all: &[Snapshot], now: i64) -> Vec<String> {
    let known = known(all, now);
    let Some(third) = known.get(LEAST - 1) else {
        return Vec::new();
    };
    // One or two with a wrong time don't change what counts as old.
    let last = third.time;
    let mut seen = BTreeSet::new();
    let mut has_whole = false;
    let mut gone = Vec::new();
    for (at, snapshot) in known.iter().enumerate() {
        let time = snapshot.time;
        let part = match last - time {
            ..=DAY => (0, time.div_euclid(HOUR)),
            ..=MONTH => (1, time.div_euclid(DAY)),
            _ => (2, time.div_euclid(WEEK)),
        };
        let is_needed = match snapshot.is_partial {
            true => !has_whole,
            false => seen.insert(part),
        };
        has_whole |= !snapshot.is_partial;
        if at >= LEAST && !is_needed {
            gone.push(snapshot.id.clone());
        }
    }
    gone
}

/// The one to give up first if there is no space
pub fn oldest(all: &[Snapshot], now: i64) -> Option<String> {
    let known = known(all, now);
    let oldest = known.get(LEAST..)?.last()?;
    Some(oldest.id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn at(time: i64) -> Snapshot {
        Snapshot {
            id: format!("s{time}"),
            time,
            is_partial: false,
        }
    }

    /// Make a backup each hour, and forget after each.
    fn run(hours: i64) -> Vec<Snapshot> {
        let mut all = Vec::new();
        for hour in 0..hours {
            let now = NOW + hour * HOUR;
            all.push(at(now));
            let gone = forget(&all, now);
            all.retain(|s| !gone.contains(&s.id));
        }
        all
    }

    #[test]
    fn old_ones_become_fewer() {
        let hours = 24 * 7 * 20;
        let all = run(hours);
        let end = NOW + (hours - 1) * HOUR;
        let within = |from: i64, to: i64| {
            let fits = |s: &&Snapshot| (from..to).contains(&(end - s.time));
            all.iter().filter(fits).count()
        };
        assert!((24..=27).contains(&within(0, DAY)), "{}", within(0, DAY));
        assert!((29..=35).contains(&within(DAY, MONTH)));
        assert!((14..=18).contains(&within(MONTH, 1000 * DAY)));
        // Doing it again changes nothing.
        assert!(forget(&all, end).is_empty());
    }

    #[test]
    fn a_clock_that_was_wrong() {
        let mut all = run(24 * 60);
        let now = NOW + 24 * 60 * HOUR;
        let before = all.len();
        // A year ahead for one backup, and right again
        all.push(at(now + 365 * DAY));
        assert!(forget(&all, now + 365 * DAY).len() <= 2);
        all.push(at(now));
        assert!(forget(&all, now).len() <= 3, "of {before}");
        // Years behind: nothing is old then.
        assert!(forget(&all, NOW - 1000 * DAY).is_empty());
    }

    #[test]
    fn parts_of_the_first_backup() {
        let partial = |time| Snapshot {
            is_partial: true,
            ..at(time)
        };
        let mut all: Vec<_> = (0..6).map(|i| partial(NOW + i)).collect();
        assert!(forget(&all, NOW + 10).is_empty());
        all.push(at(NOW + 7));
        assert_eq!(forget(&all, NOW + 10).len(), 4);
    }

    #[test]
    fn the_last_ones_stay() {
        assert_eq!(oldest(&[at(1), at(2), at(3)], NOW), None);
        assert_eq!(
            oldest(&[at(2), at(1), at(3), at(4)], NOW).as_deref(),
            Some("s1")
        );
        assert_eq!(oldest(&[], NOW), None);
        assert!(forget(&[at(NOW), at(NOW + 1), at(NOW + 2)], NOW).is_empty());
    }
}

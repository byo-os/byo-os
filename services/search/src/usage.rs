//! What people open, and what they choose for which words. It can't be made again, so it isn't in the cache.

use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension as _, params};

/// After so many days, something counts half.
const HALF: f64 = 30.0;
/// If people choose something else so many times, what they chose before no longer comes first.
const MISSES: i64 = 3;
/// How long beginnings of what was typed are remembered
const LONGEST: usize = 40;

const TABLES: &str = "
CREATE TABLE IF NOT EXISTS used(uri TEXT PRIMARY KEY, day REAL NOT NULL) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS picked(
    query TEXT NOT NULL, uri TEXT NOT NULL, day REAL NOT NULL, misses INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY(query, uri)) WITHOUT ROWID;
";

pub struct Usage {
    db: Connection,
}

/// Days since 1970, with parts of them
pub fn today() -> f64 {
    let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    time.map_or(0.0, |t| t.as_secs_f64() / 86_400.0)
}

/// Only one number is kept: the day on which it will count 1. So nothing has to be changed as time passes.
fn count(day: f64, today: f64) -> f64 {
    ((day - today) / HALF).exp2().min(1e6)
}

/// The same with one more
fn one_more(day: Option<f64>, today: f64) -> f64 {
    let before = day.map_or(0.0, |d| count(d, today));
    today + (before + 1.0).log2() * HALF
}

impl Usage {
    pub fn open(folder: &Path) -> rusqlite::Result<Self> {
        byo_kit::folders::keep_private(folder)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))?;
        let db = Connection::open(folder.join("usage.db"))?;
        db.busy_timeout(Duration::from_secs(2))?;
        db.query_row("PRAGMA secure_delete = ON", [], |_| Ok(()))?;
        db.execute_batch(TABLES)?;
        Ok(Self { db })
    }

    /// If there is no place for it, it is only remembered for now.
    pub fn in_memory() -> rusqlite::Result<Self> {
        let db = Connection::open_in_memory()?;
        db.execute_batch(TABLES)?;
        Ok(Self { db })
    }

    /// Someone has opened something, after having typed `query`, see [`crate::words::folded`].
    pub fn add(&mut self, uri: &str, query: &str, today: f64) -> rusqlite::Result<()> {
        let change = self.db.transaction()?;
        let find = "SELECT day FROM used WHERE uri = ?1";
        let day: Option<f64> = change.query_row(find, [uri], |r| r.get(0)).optional()?;
        // A clock that was wrong once shouldn't count for years.
        let day = day.filter(|d| *d < today + 365.0);
        let new = one_more(day, today);
        change.execute(
            "INSERT OR REPLACE INTO used VALUES(?1, ?2)",
            params![uri, new],
        )?;
        // Whoever took it for “bud” gets it for “bu” as well.
        let ends = query
            .char_indices()
            .map(|(at, c)| at + c.len_utf8())
            .filter(|end| *end <= LONGEST);
        for end in ends {
            let start = &query[..end];
            if start.ends_with(char::is_whitespace) {
                continue;
            }
            change.execute(
                "UPDATE picked SET misses = misses + 1 WHERE query = ?1 AND uri <> ?2",
                [start, uri],
            )?;
            change.execute(
                "DELETE FROM picked WHERE query = ?1 AND misses >= ?2",
                params![start, MISSES],
            )?;
            let find = "SELECT day FROM picked WHERE query = ?1 AND uri = ?2";
            let day: Option<f64> = change
                .query_row(find, [start, uri], |r| r.get(0))
                .optional()?;
            let new = one_more(day.filter(|d| *d < today + 365.0), today);
            change.execute(
                "INSERT OR REPLACE INTO picked(query, uri, day) VALUES(?1, ?2, ?3)",
                params![start, uri, new],
            )?;
        }
        change.commit()
    }

    /// How often it was opened, and how often it was chosen for this, where what is long ago counts less
    pub fn of(&self, uri: &str, query: &str, today: f64) -> (f64, f64) {
        let ask = |text: &str, values: &[&str]| -> f64 {
            let mut find = match self.db.prepare_cached(text) {
                Ok(find) => find,
                Err(_) => return 0.0,
            };
            let day = find.query_row(rusqlite::params_from_iter(values), |r| r.get::<_, f64>(0));
            day.map_or(0.0, |d| count(d, today))
        };
        let used = ask("SELECT day FROM used WHERE uri = ?1", &[uri]);
        let picked = ask(
            "SELECT day FROM picked WHERE uri = ?1 AND query = ?2",
            &[uri, query],
        );
        (used, picked)
    }

    /// What was chosen for this before, even if it wouldn't be found by its name any more
    pub fn picked(&self, query: &str) -> Vec<String> {
        let all = || {
            let mut find = self.db.prepare_cached(
                "SELECT uri FROM picked WHERE query = ?1 ORDER BY day DESC LIMIT 5",
            )?;
            find.query_map([query], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<String>>>()
        };
        all().unwrap_or_default()
    }

    /// What has counted nearly nothing for a long time is only in the way.
    pub fn tidy(&self, today: f64) -> rusqlite::Result<()> {
        let old = today - 8.0 * HALF;
        self.db.execute("DELETE FROM used WHERE day < ?1", [old])?;
        self.db
            .execute("DELETE FROM picked WHERE day < ?1", [old])?;
        Ok(())
    }

    pub fn forget(&self) -> rusqlite::Result<()> {
        self.db
            .execute_batch("DELETE FROM used; DELETE FROM picked; VACUUM;")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn less_with_time() {
        let mut usage = Usage::in_memory().unwrap();
        for _ in 0..4 {
            usage.add("a", "", 100.0).unwrap();
        }
        let close = |a: f64, b: f64| (a - b).abs() < 0.001;
        assert!(close(usage.of("a", "", 100.0).0, 4.0));
        assert!(close(usage.of("a", "", 130.0).0, 2.0));
        assert_eq!(usage.of("b", "", 100.0).0, 0.0);
        usage.tidy(1000.0).unwrap();
        assert_eq!(usage.of("a", "", 100.0).0, 0.0);
    }

    #[test]
    fn what_is_chosen() {
        let mut usage = Usage::in_memory().unwrap();
        usage.add("budget 2026", "bud ge", 100.0).unwrap();
        for query in ["b", "bu", "bud", "bud g", "bud ge"] {
            assert!(usage.of("budget 2026", query, 100.0).1 >= 1.0, "{query}");
        }
        assert_eq!(usage.of("budget 2026", "budg", 100.0).1, 0.0);
        assert_eq!(usage.picked("bu"), ["budget 2026"]);
        // Someone wants something else now.
        for _ in 0..2 {
            usage.add("button", "bu", 100.0).unwrap();
        }
        assert!(usage.of("budget 2026", "bu", 100.0).1 >= 1.0);
        usage.add("button", "bu", 100.0).unwrap();
        assert_eq!(usage.of("budget 2026", "bu", 100.0).1, 0.0);
        assert!(usage.of("budget 2026", "bud", 100.0).1 >= 1.0);
        usage.add("ä", &"ä".repeat(1000), 100.0).unwrap();
        usage.forget().unwrap();
        assert_eq!(usage.picked("bu"), Vec::<String>::new());
    }
}

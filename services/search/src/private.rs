//! `private.db`: mail, contacts and so on, as apps have told us. It is apart from the files, as others may ask for those.
//! What is deleted here is really gone, which needs the exact words that were put in. So all of it is kept.

use std::fs;
use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension as _, Transaction, params};

use crate::db::{pack, unpack};
use crate::kinds::Kind;
use crate::query::Query;
use crate::rank::{Facts, of_name};
use crate::results::{Hit, Item};
use crate::usage::Usage;
use crate::words::{folded, for_index, for_query, snippet};

/// This has to change if `words::for_index` does, as words are deleted by writing them again.
const SCHEMA: i64 = 1;
/// Those of an app that hasn't been seen for so many days are deleted.
const FORGOTTEN: i64 = 90;
/// What one source can have
const MOST_ITEMS: i64 = 500_000;

const TABLES: &str = "
CREATE TABLE source(
    name TEXT PRIMARY KEY, cursor TEXT NOT NULL DEFAULT '', version TEXT NOT NULL DEFAULT '',
    pass INTEGER NOT NULL DEFAULT 0, is_full INTEGER NOT NULL DEFAULT 0, seen INTEGER NOT NULL,
    label TEXT NOT NULL DEFAULT '', app TEXT NOT NULL DEFAULT '') WITHOUT ROWID;
CREATE TABLE item(
    id INTEGER PRIMARY KEY, source TEXT NOT NULL, key TEXT NOT NULL, kind INTEGER NOT NULL, title TEXT NOT NULL,
    people TEXT NOT NULL, date INTEGER, uri TEXT NOT NULL, text BLOB NOT NULL, pass INTEGER NOT NULL);
CREATE UNIQUE INDEX item_key ON item(source, key);
CREATE INDEX item_date ON item(date DESC);
CREATE VIRTUAL TABLE words USING fts5(title, author, body, content='',
    tokenize='unicode61 remove_diacritics 2');
INSERT INTO words(words, rank) VALUES('secure-delete', 1);
";

pub struct Private {
    db: Connection,
}

/// What we know of a source
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Known {
    pub cursor: String,
    /// The version that all was read of
    pub version: String,
}

/// One part of what a source has
#[derive(Debug, Clone, Default)]
pub struct Part {
    pub items: Vec<Item>,
    /// Where the next one begins
    pub next: String,
    pub has_more: bool,
    /// Which version of the source this is about
    pub version: String,
}

fn connect(path: &Path) -> rusqlite::Result<Connection> {
    let db = Connection::open(path)?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))?;
    db.pragma_update(None, "synchronous", "NORMAL")?;
    db.query_row("PRAGMA secure_delete = ON", [], |_| Ok(()))?;
    Ok(db)
}

fn forget(change: &Transaction, id: i64) -> rusqlite::Result<()> {
    let find = "SELECT title, people, text FROM item WHERE id = ?1";
    let (title, people, text): (String, String, Vec<u8>) = change
        .prepare_cached(find)?
        .query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    change
        .prepare_cached(
            "INSERT INTO words(words, rowid, title, author, body) VALUES('delete', ?1, ?2, ?3, ?4)",
        )?
        .execute(params![
            id,
            for_index(&title),
            for_index(&people),
            for_index(&unpack(&text))
        ])?;
    change
        .prepare_cached("DELETE FROM item WHERE id = ?1")?
        .execute([id])?;
    Ok(())
}

impl Private {
    pub fn open(folder: &Path) -> rusqlite::Result<Self> {
        byo_kit::folders::keep_private(folder)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))?;
        let path = folder.join("private.db");
        let try_open = || -> rusqlite::Result<Option<Connection>> {
            let db = connect(&path)?;
            let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
            let state: String = db.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
            Ok((version == SCHEMA && state == "ok").then_some(db))
        };
        if let Ok(Some(db)) = try_open() {
            return Ok(Self { db });
        }
        for end in ["private.db", "private.db-wal", "private.db-shm"] {
            let _ = fs::remove_file(folder.join(end));
        }
        let db = connect(&path)?;
        db.execute_batch(TABLES)?;
        db.pragma_update(None, "user_version", SCHEMA)?;
        Ok(Self { db })
    }

    pub fn known(&self, source: &str) -> Known {
        let find = "SELECT cursor, version FROM source WHERE name = ?1";
        let found = self.db.query_row(find, [source], |r| {
            Ok(Known {
                cursor: r.get(0)?,
                version: r.get(1)?,
            })
        });
        found.unwrap_or_default()
    }

    /// It is there, and this is what it is called.
    pub fn seen(&self, source: &str, label: &str, app: &str, today: i64) -> rusqlite::Result<()> {
        self.db.execute(
            "INSERT INTO source(name, seen, label, app) VALUES(?1, ?2, ?3, ?4)
             ON CONFLICT(name) DO UPDATE SET seen = ?2, label = ?3, app = ?4",
            params![source, today, label, app],
        )?;
        Ok(())
    }

    /// It doesn't know where we were, so all is asked for again. What isn't mentioned then is deleted.
    pub fn reset(&self, source: &str) -> rusqlite::Result<()> {
        self.db.execute(
            "UPDATE source SET cursor = '', version = '' WHERE name = ?1",
            [source],
        )?;
        Ok(())
    }

    /// Put a part in, together with where the next one begins, so that neither can be there without the other.
    pub fn store(&mut self, source: &str, since: &str, part: &Part) -> rusqlite::Result<()> {
        let change = self.db.transaction()?;
        if since.is_empty() {
            change.execute(
                "UPDATE source SET pass = pass + 1, is_full = 1 WHERE name = ?1",
                [source],
            )?;
        }
        let find = "SELECT pass, is_full, cursor FROM source WHERE name = ?1";
        let (pass, is_full, cursor): (i64, bool, String) =
            change.query_row(find, [source], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        // An answer to a question from before, such as before a reset
        if cursor != since {
            return Ok(());
        }
        let mut count: i64 = change.query_row(
            "SELECT count(*) FROM item WHERE source = ?1",
            [source],
            |r| r.get(0),
        )?;
        for item in &part.items {
            let find = "SELECT id, kind, title, people, date, uri, text FROM item WHERE source = ?1 AND key = ?2";
            let old = change
                .prepare_cached(find)?
                .query_row([source, &item.key], |r| {
                    let is_same = !item.is_gone
                        && r.get::<_, i64>(1)? == i64::from(item.kind.code())
                        && r.get::<_, String>(2)? == item.title
                        && r.get::<_, String>(3)? == item.people
                        && r.get::<_, Option<i64>>(4)? == item.date
                        && r.get::<_, String>(5)? == item.uri
                        && unpack(&r.get::<_, Vec<u8>>(6)?) == item.text;
                    Ok((r.get::<_, i64>(0)?, is_same))
                })
                .optional()?;
            // Those who begin again say much that we know already.
            if let Some((old, true)) = old {
                change
                    .prepare_cached("UPDATE item SET pass = ?2 WHERE id = ?1")?
                    .execute([old, pass])?;
                continue;
            }
            if let Some((old, _)) = old {
                forget(&change, old)?;
                count -= 1;
            }
            if item.is_gone || count >= MOST_ITEMS {
                continue;
            }
            count += 1;
            change
                .prepare_cached(
                    "INSERT INTO item(source, key, kind, title, people, date, uri, text, pass)
                     VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                )?
                .execute(params![
                    source,
                    item.key,
                    i64::from(item.kind.code()),
                    item.title,
                    item.people,
                    item.date,
                    item.uri,
                    pack(&item.text),
                    pass
                ])?;
            change
                .prepare_cached(
                    "INSERT INTO words(rowid, title, author, body) VALUES(?1, ?2, ?3, ?4)",
                )?
                .execute(params![
                    change.last_insert_rowid(),
                    for_index(&item.title),
                    for_index(&item.people),
                    for_index(&item.text)
                ])?;
        }
        change.execute(
            "UPDATE source SET cursor = ?2 WHERE name = ?1",
            [source, &part.next],
        )?;
        if !part.has_more {
            if is_full {
                let gone = {
                    let mut find =
                        change.prepare("SELECT id FROM item WHERE source = ?1 AND pass < ?2")?;
                    let all = find.query_map(params![source, pass], |r| r.get(0))?;
                    all.collect::<rusqlite::Result<Vec<i64>>>()?
                };
                for id in gone {
                    forget(&change, id)?;
                }
            }
            change.execute(
                "UPDATE source SET version = ?2, is_full = 0 WHERE name = ?1",
                [source, &part.version],
            )?;
        }
        change.commit()
    }

    /// Delete all that a source had
    pub fn remove(&mut self, source: &str) -> rusqlite::Result<()> {
        let change = self.db.transaction()?;
        let all = {
            let mut find = change.prepare("SELECT id FROM item WHERE source = ?1")?;
            let all = find.query_map([source], |r| r.get(0))?;
            all.collect::<rusqlite::Result<Vec<i64>>>()?
        };
        for id in all {
            forget(&change, id)?;
        }
        change.execute("DELETE FROM source WHERE name = ?1", [source])?;
        change.commit()?;
        self.db
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
    }

    /// Delete what is from apps that haven't been there for long. `today` is in days since 1970.
    pub fn tidy(&mut self, today: i64) -> rusqlite::Result<()> {
        let old = {
            // A clock that was wrong doesn't delete anything either.
            let mut find = self.db.prepare("SELECT name FROM source WHERE seen < ?1")?;
            let all = find.query_map([today - FORGOTTEN], |r| r.get(0))?;
            all.collect::<rusqlite::Result<Vec<String>>>()?
        };
        old.iter().try_for_each(|s| self.remove(s))
    }

    /// The best ones for a question. `is_off` says which sources aren't searched.
    pub fn find(
        &self,
        query: &Query,
        limit: usize,
        usage: Option<&Usage>,
        is_off: impl Fn(&str) -> bool,
    ) -> rusqlite::Result<Vec<Hit>> {
        if query.is_empty() || !query.filter.allows_items() {
            return Ok(Vec::new());
        }
        // For few letters, only titles, or there would be too many.
        let short = || {
            let all = query.all.iter().map(|g| for_query(&g.first()?.text, true));
            let all: Option<Vec<String>> = all.collect();
            all.filter(|a| !a.is_empty())
                .map(|a| format!("{{title author}} : ({})", a.join(" AND ")))
        };
        let words = query.for_words().or_else(short);
        const ROW: &str =
            "i.id, i.kind, i.title, i.people, i.date, i.uri, i.source, s.label, s.app";
        let text = match &words {
            Some(_) => format!(
                "SELECT {ROW}, bm25(words, 8.0, 4.0, 1.0) FROM words JOIN item i ON i.id = words.rowid
                 JOIN source s ON s.name = i.source WHERE words MATCH ?1 ORDER BY 10 LIMIT 500"
            ),
            None if query.all.is_empty() => format!(
                "SELECT {ROW}, 0.0 FROM item i JOIN source s ON s.name = i.source WHERE ?1 IS NULL
                 ORDER BY i.date DESC LIMIT 5000"
            ),
            None => return Ok(Vec::new()),
        };
        let today = crate::usage::today();
        let mut find = self.db.prepare(&text)?;
        let mut rows = find.query([&words])?;
        let mut hits: Vec<(i64, Hit)> = Vec::new();
        while let Some(row) = rows.next()? {
            let kind = Kind::from_code(row.get(1)?);
            let date: Option<i64> = row.get(4)?;
            let source: String = row.get(6)?;
            if !query.filter.has_kind(kind) || !is_when(query, date) || is_off(&source) {
                continue;
            }
            let title: String = row.get(2)?;
            let uri: String = row.get(5)?;
            let (used, picked) = usage.map_or((0.0, 0.0), |u| u.of(&uri, &query.whole, today));
            let facts = Facts {
                name: of_name(&folded(&title), query).0,
                words: row.get(9)?,
                is_vague: query.is_vague(),
                used,
                picked,
                // What is still to come is as good as today.
                age: date.map_or(365.0, |d| today - d as f64 / 86_400.0),
                bonus: kind.bonus(),
                depth: 0,
            };
            let people: String = row.get(3)?;
            let hit = Hit {
                kind: kind.name().into(),
                title,
                detail: people.lines().take(3).collect::<Vec<_>>().join(", "),
                uri,
                app: row.get(8)?,
                source,
                label: row.get(7)?,
                date,
                score: facts.score(),
                ..Hit::default()
            };
            hits.push((row.get(0)?, hit));
        }
        hits.sort_by(|(_, a), (_, b)| b.score.total_cmp(&a.score));
        hits.truncate(limit);
        let wanted: Vec<String> = query.terms().map(|t| t.plain.clone()).collect();
        for (id, hit) in &mut hits {
            let text: Vec<u8> =
                self.db
                    .query_row("SELECT text FROM item WHERE id = ?1", [&*id], |r| r.get(0))?;
            hit.snippet = snippet(&unpack(&text), &wanted);
        }
        Ok(hits.into_iter().map(|(_, h)| h).collect())
    }

    pub fn count(&self) -> i64 {
        let count = self
            .db
            .query_row("SELECT count(*) FROM item", [], |r| r.get(0));
        count.unwrap_or(0)
    }
}

fn is_when(query: &Query, date: Option<i64>) -> bool {
    let Some(days) = query.filter.changed else {
        return true;
    };
    let day = date.and_then(|d| {
        let time = jiff::Timestamp::from_second(d).ok()?;
        Some(time.to_zoned(jiff::tz::TimeZone::system()).date())
    });
    day.is_some_and(|day| days.from.is_none_or(|f| f <= day) && days.to.is_none_or(|t| day < t))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::folder;

    fn item(key: &str, title: &str, text: &str) -> Item {
        Item {
            key: key.into(),
            kind: Kind::Mail,
            title: title.into(),
            people: "Ana Lee".into(),
            date: Some(1_766_966_400),
            text: text.into(),
            uri: format!("mail:{key}"),
            is_gone: false,
        }
    }

    fn part(items: Vec<Item>, next: &str, has_more: bool) -> Part {
        Part {
            items,
            next: next.into(),
            has_more,
            version: "v1".into(),
        }
    }

    fn find(db: &Private, text: &str) -> Vec<String> {
        let query = Query::parse(
            text,
            jiff::civil::date(2026, 12, 29),
            jiff::civil::Weekday::Monday,
        );
        let hits = db.find(&query, 10, None, |s| s == "off:all").unwrap();
        hits.into_iter().map(|h| h.uri).collect()
    }

    #[test]
    fn parts_and_crashes() {
        let folder = folder("private");
        let mut db = Private::open(&folder).unwrap();
        db.seen("mail:all", "Mail", "byo-mailbox", 20_000).unwrap();
        db.store(
            "mail:all",
            "",
            &part(
                vec![item("1", "Budget", "zebra"), item("2", "Plan", "東京都")],
                "a",
                true,
            ),
        )
        .unwrap();
        // The same answer again, as if we had crashed after it
        db.store(
            "mail:all",
            "",
            &part(vec![item("1", "Budget", "zebra")], "a", true),
        )
        .unwrap();
        assert_eq!(
            db.known("mail:all"),
            Known {
                cursor: "a".into(),
                version: String::new()
            }
        );
        db.store(
            "mail:all",
            "a",
            &part(vec![item("3", "Zebra", "")], "b", false),
        )
        .unwrap();
        assert_eq!(db.known("mail:all").version, "v1");
        assert_eq!(find(&db, "zebra"), ["mail:3", "mail:1"]);
        assert_eq!(find(&db, "京都"), ["mail:2"]);
        // One that comes too late
        db.store(
            "mail:all",
            "a",
            &part(vec![item("9", "Late", "")], "x", false),
        )
        .unwrap();
        assert_eq!(find(&db, "late"), Vec::<String>::new());

        // It has forgotten where we were, and one is gone meanwhile.
        db.reset("mail:all").unwrap();
        db.store(
            "mail:all",
            "",
            &part(vec![item("3", "Zebra", "")], "c", false),
        )
        .unwrap();
        assert_eq!(find(&db, "zebra"), ["mail:3"]);
        assert_eq!(
            (find(&db, "ze"), find(&db, "from:ana").len(), db.count()),
            (vec!["mail:3".into()], 1, 1)
        );
        let gone = Item {
            is_gone: true,
            ..item("3", "", "")
        };
        db.store("mail:all", "c", &part(vec![gone], "d", false))
            .unwrap();
        assert_eq!(db.count(), 0);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_is_deleted_is_gone() {
        let folder = folder("private-gone");
        let mut db = Private::open(&folder).unwrap();
        db.seen("mail:all", "Mail", "a", 20_000).unwrap();
        let items = (0..50)
            .map(|n| item(&n.to_string(), "A quetzalcoatl", "more of xylophones"))
            .collect();
        db.store("mail:all", "", &part(items, "a", false)).unwrap();
        db.tidy(20_000 + FORGOTTEN).unwrap();
        assert_eq!(db.count(), 50);
        db.tidy(20_001 + FORGOTTEN).unwrap();
        assert_eq!(db.count(), 0);
        for file in fs::read_dir(&folder).unwrap() {
            let bytes = fs::read(file.unwrap().path()).unwrap();
            for word in ["uetzalcoatl", "ylophones"] {
                assert!(
                    memchr::memmem::find(&bytes, word.as_bytes()).is_none(),
                    "{word}"
                );
            }
        }
        fs::remove_dir_all(folder).unwrap();
    }
}

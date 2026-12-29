//! `files.db`: which files there are, and the words in them. Only the indexer writes to it. The words themselves aren't
//! kept, only where they are, so it is about a quarter as large as the text.
//!
//! A file is known by its folder and name, never by the number of its disk or its inode: those change by themselves, and
//! then all would be read again.

use std::ffi::OsStr;
use std::fs;
use std::io::{Read as _, Write as _};
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, OptionalExtension as _, params};

use crate::extract::Extract;
use crate::kinds::{Kind, READERS, Reader};
use crate::names::{Change, Named, day_of};
use crate::words::{folded, for_index};

/// If this isn't what is in the file, everything is read again.
const SCHEMA: i64 = 1;

const TABLES: &str = "
CREATE TABLE file(
    id INTEGER PRIMARY KEY,
    parent INTEGER NOT NULL,
    name BLOB NOT NULL,
    kind INTEGER NOT NULL,
    size INTEGER NOT NULL,
    mtime INTEGER NOT NULL,
    ctime INTEGER NOT NULL,
    ino INTEGER NOT NULL,
    state INTEGER NOT NULL,
    early INTEGER NOT NULL DEFAULT 0,
    due INTEGER NOT NULL DEFAULT 0,
    read INTEGER NOT NULL DEFAULT 0,
    reader INTEGER NOT NULL DEFAULT 0,
    tries INTEGER NOT NULL DEFAULT 0,
    hash INTEGER NOT NULL DEFAULT 0);
CREATE UNIQUE INDEX file_place ON file(parent, name);
CREATE INDEX file_waiting ON file(early DESC, mtime DESC) WHERE state = 1;
CREATE INDEX file_failed ON file(id) WHERE state = 3;
CREATE INDEX file_time ON file(mtime DESC);
CREATE TABLE fact(
    id INTEGER PRIMARY KEY, title TEXT, author TEXT, seconds INTEGER, taken INTEGER, camera TEXT);
CREATE TABLE text(id INTEGER PRIMARY KEY, body BLOB NOT NULL);
CREATE TABLE about(key TEXT PRIMARY KEY, value) WITHOUT ROWID;
CREATE VIRTUAL TABLE words USING fts5(title, author, body, content='', contentless_delete=1,
    tokenize='unicode61 remove_diacritics 2');
";

/// What is known about a file or folder
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i64)]
pub enum State {
    /// Only its name matters.
    Name = 0,
    /// Its text will be read.
    Waiting = 1,
    Done = 2,
    /// Nobody could read it.
    Failed = 3,
    /// The program that reads it isn't installed.
    Missing = 4,
    /// A folder that isn't looked into
    Closed = 5,
    /// A folder with another disk. If that is away, what was on it stays.
    Mount = 6,
}

impl State {
    fn from_code(code: i64) -> Self {
        match code {
            1 => Self::Waiting,
            2 => Self::Done,
            3 => Self::Failed,
            4 => Self::Missing,
            5 => Self::Closed,
            6 => Self::Mount,
            _ => Self::Name,
        }
    }
}

/// What the disk says about a file. If all is the same, it hasn't changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stamp {
    pub size: i64,
    pub mtime: i64,
    pub ctime: i64,
    pub ino: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: i64,
    pub parent: i64,
    pub name: Vec<u8>,
    pub kind: Kind,
    pub stamp: Stamp,
    pub state: State,
    /// When it was read, in seconds since 1970
    pub read: i64,
    pub tries: i64,
    pub hash: i64,
    pub reader: i64,
}

const ROW: &str =
    "id, parent, name, kind, size, mtime, ctime, ino, state, read, tries, hash, reader";

fn row(row: &rusqlite::Row) -> rusqlite::Result<Row> {
    Ok(Row {
        id: row.get(0)?,
        parent: row.get(1)?,
        name: row.get(2)?,
        kind: Kind::from_code(row.get(3)?),
        stamp: Stamp {
            size: row.get(4)?,
            mtime: row.get(5)?,
            ctime: row.get(6)?,
            ino: row.get(7)?,
        },
        state: State::from_code(row.get(8)?),
        read: row.get(9)?,
        tries: row.get(10)?,
        hash: row.get(11)?,
        reader: row.get(12)?,
    })
}

/// How a file should be entered
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Entry<'a> {
    pub parent: i64,
    pub name: &'a OsStr,
    pub kind: Kind,
    pub stamp: Stamp,
    pub state: State,
    /// Others can wait for it.
    pub is_early: bool,
    /// When it may be read, in seconds since 1970
    pub due: i64,
    pub depth: u8,
}

impl Entry<'_> {
    fn change(&self, id: i64) -> Change {
        let new = Named {
            parent: self.parent,
            name: folded(&self.name.to_string_lossy()),
            kind: self.kind,
            day: day_of(self.stamp.mtime),
            depth: self.depth,
        };
        Change { id, new: Some(new) }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub files: i64,
    pub waiting: i64,
    pub failed: i64,
}

pub struct Index {
    db: Connection,
    folder: PathBuf,
    /// Names that have changed since they were last taken
    changes: Vec<Change>,
    /// Rows and bytes since the last commit
    open_rows: usize,
    open_bytes: usize,
    is_open: bool,
}

/// How much is written at once
const MOST_ROWS: usize = 500;
const MOST_BYTES: usize = 8 << 20;

pub fn path_in(folder: &Path) -> PathBuf {
    folder.join("files.db")
}

/// A connection for one question, which can't change anything
pub fn reader(folder: &Path) -> rusqlite::Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = Connection::open_with_flags(path_in(folder), flags)?;
    db.busy_timeout(Duration::from_secs(2))?;
    Ok(db)
}

fn connect(path: &Path) -> rusqlite::Result<Connection> {
    let db = Connection::open(path)?;
    db.busy_timeout(Duration::from_secs(10))?;
    // Returns the new mode, so it isn't an ordinary change.
    db.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))?;
    db.pragma_update(None, "synchronous", "NORMAL")?;
    // What is deleted is overwritten.
    db.query_row("PRAGMA secure_delete = ON", [], |_| Ok(()))?;
    // 8 MB
    db.pragma_update(None, "cache_size", -8192_i64)?;
    Ok(db)
}

fn is_broken(error: &rusqlite::Error) -> bool {
    use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
    matches!(
        error.sqlite_error_code(),
        Some(DatabaseCorrupt | NotADatabase)
    )
}

fn is_whole(db: &Connection) -> bool {
    let found = db.query_row("PRAGMA quick_check(1)", [], |r| r.get::<_, String>(0));
    found.is_ok_and(|f| f == "ok")
}

fn remove(folder: &Path) {
    for end in ["", "-wal", "-shm"] {
        let mut path = path_in(folder).into_os_string();
        path.push(end);
        let _ = fs::remove_file(path);
    }
}

impl Index {
    /// Open it, or make a new one if there is none, or it is broken. `is_new` starts again in any case.
    pub fn open(folder: &Path, is_new: bool) -> rusqlite::Result<Self> {
        byo_kit::folders::keep_private(folder)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))?;
        let marker = folder.join("in-use");
        if is_new {
            remove(folder);
        }
        let was_closed = !marker.exists();
        let try_open = || -> rusqlite::Result<Option<Connection>> {
            let db = connect(&path_in(folder))?;
            let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
            let is_fine = version == SCHEMA && (was_closed || is_whole(&db));
            Ok(is_fine.then_some(db))
        };
        let db = match try_open() {
            Ok(Some(db)) => db,
            // A full disk or so says nothing about the file.
            Err(e) if !is_broken(&e) => return Err(e),
            _ => {
                tracing::info!("making a new index");
                remove(folder);
                let db = connect(&path_in(folder))?;
                db.execute_batch(TABLES)?;
                db.pragma_update(None, "user_version", SCHEMA)?;
                db
            }
        };
        let _ = fs::write(&marker, "");
        let mut index = Self {
            db,
            folder: folder.to_owned(),
            changes: Vec::new(),
            open_rows: 0,
            open_bytes: 0,
            is_open: false,
        };
        index.check_readers()?;
        index.blame()?;
        index.commit()?;
        Ok(index)
    }

    /// End properly, so that nothing has to be checked the next time.
    pub fn close(mut self) {
        if self.commit().is_err() {
            return;
        }
        let _ = self
            .db
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
        let folder = self.folder.clone();
        if self.db.close().is_ok() {
            let _ = fs::remove_file(folder.join("in-use"));
        }
    }

    pub fn db(&self) -> &Connection {
        &self.db
    }

    /// Everything until the next commit is written at once, or not at all.
    fn begin(&mut self) -> rusqlite::Result<()> {
        if !self.is_open {
            self.db.execute_batch("BEGIN IMMEDIATE")?;
            self.is_open = true;
        }
        Ok(())
    }

    pub fn commit(&mut self) -> rusqlite::Result<()> {
        if self.is_open {
            self.db.execute_batch("COMMIT")?;
            self.is_open = false;
            (self.open_rows, self.open_bytes) = (0, 0);
        }
        Ok(())
    }

    /// Whether enough has come together to commit it
    pub fn is_full(&self) -> bool {
        self.open_rows >= MOST_ROWS || self.open_bytes >= MOST_BYTES
    }

    pub fn has_uncommitted(&self) -> bool {
        self.is_open
    }

    /// The names that have changed. They are only true after the next commit.
    pub fn take_changes(&mut self) -> Vec<Change> {
        std::mem::take(&mut self.changes)
    }

    pub fn about(&self, key: &str) -> rusqlite::Result<Option<i64>> {
        let mut find = self
            .db
            .prepare_cached("SELECT value FROM about WHERE key = ?1")?;
        find.query_row([key], |r| r.get(0)).optional()
    }

    pub fn set_about(&mut self, key: &str, value: i64) -> rusqlite::Result<()> {
        self.begin()?;
        self.db.execute(
            "INSERT OR REPLACE INTO about VALUES(?1, ?2)",
            params![key, value],
        )?;
        Ok(())
    }

    /// If a reader has learned something, what it has read is read again. The old words stay until then.
    fn check_readers(&mut self) -> rusqlite::Result<()> {
        for reader in READERS {
            let key = format!("reader-{}", reader.number());
            if self.about(&key)? == Some(reader.stamp()) {
                continue;
            }
            self.begin()?;
            let number = i64::from(reader.number()) * 1000;
            self.db.execute(
                "UPDATE file SET state = 1, due = 0, tries = 0, hash = 0
                 WHERE state IN (2, 3) AND reader >= ?1 AND reader < ?1 + 1000 AND reader <> ?2",
                params![number, reader.stamp()],
            )?;
            self.set_about(&key, reader.stamp())?;
        }
        Ok(())
    }

    /// Files whose program is there now can be read.
    pub fn found_program(&mut self, reader: Reader) -> rusqlite::Result<usize> {
        self.begin()?;
        self.db.execute(
            "UPDATE file SET state = 1, due = 0 WHERE state = 4 AND reader = ?1",
            [reader.stamp()],
        )
    }

    fn trying(&self) -> PathBuf {
        self.folder.join("trying")
    }

    /// Remember which file is being read, so that one that makes us crash isn't read for ever.
    pub fn set_trying(&self, id: Option<i64>) {
        let path = self.trying();
        let result = match id {
            Some(id) => fs::File::create(&path).and_then(|mut f| write!(f, "{id}")),
            None => fs::remove_file(&path),
        };
        if let Err(e) = result
            && id.is_some()
        {
            tracing::warn!("can't write {}: {e}", path.display());
        }
    }

    /// It may have been the last file that ended us. Being killed for something else can happen a few times.
    fn blame(&mut self) -> rusqlite::Result<()> {
        let mut text = String::new();
        let file = fs::File::open(self.trying());
        if file.is_ok_and(|f| f.take(32).read_to_string(&mut text).is_ok())
            && let Ok(id) = text.trim().parse::<i64>()
        {
            self.fail(id, 1, 0)?;
        }
        self.set_trying(None);
        Ok(())
    }

    /// Reading it went wrong. After 6 points, only its name counts, until it changes.
    pub fn fail(&mut self, id: i64, points: i64, due: i64) -> rusqlite::Result<()> {
        self.begin()?;
        self.db.execute(
            "UPDATE file SET tries = tries + ?2, due = ?3, state = CASE WHEN tries + ?2 >= 6 THEN 3 ELSE 1 END
             WHERE id = ?1 AND state = 1",
            params![id, points, due],
        )?;
        Ok(())
    }

    /// The ID of the folder that everything is in. If it is another one than before, nothing before counts.
    pub fn root(&mut self, path: &Path) -> rusqlite::Result<i64> {
        let find = "SELECT id, name FROM file WHERE parent = 0";
        let found = self
            .db
            .query_row(find, [], |r| Ok((r.get(0)?, r.get::<_, Vec<u8>>(1)?)));
        if let Some((id, name)) = found.optional()? {
            if name == path.as_os_str().as_bytes() {
                return Ok(id);
            }
            self.remove(id)?;
        }
        self.add(&Entry {
            parent: 0,
            name: path.as_os_str(),
            kind: Kind::Folder,
            stamp: Stamp::default(),
            state: State::Name,
            is_early: false,
            due: 0,
            depth: 1,
        })
    }

    pub fn row(&self, id: i64) -> rusqlite::Result<Option<Row>> {
        let mut find = self
            .db
            .prepare_cached(&format!("SELECT {ROW} FROM file WHERE id = ?1"))?;
        find.query_row([id], row).optional()
    }

    pub fn child(&self, parent: i64, name: &OsStr) -> rusqlite::Result<Option<Row>> {
        let text = format!("SELECT {ROW} FROM file WHERE parent = ?1 AND name = ?2");
        let mut find = self.db.prepare_cached(&text)?;
        find.query_row(params![parent, name.as_bytes()], row)
            .optional()
    }

    pub fn children(&self, parent: i64) -> rusqlite::Result<Vec<Row>> {
        let text = format!("SELECT {ROW} FROM file WHERE parent = ?1");
        let mut find = self.db.prepare_cached(&text)?;
        find.query_map([parent], row)?.collect()
    }

    pub fn add(&mut self, entry: &Entry) -> rusqlite::Result<i64> {
        self.begin()?;
        let stamp = entry.stamp;
        self.db
            .prepare_cached(
                "INSERT INTO file(parent, name, kind, size, mtime, ctime, ino, state, early, due)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?
            .execute(params![
                entry.parent,
                entry.name.as_bytes(),
                i64::from(entry.kind.code()),
                stamp.size,
                stamp.mtime,
                stamp.ctime,
                stamp.ino,
                entry.state as i64,
                i64::from(entry.is_early),
                entry.due,
            ])?;
        let id = self.db.last_insert_rowid();
        self.changes.push(entry.change(id));
        self.open_rows += 1;
        Ok(id)
    }

    /// Something has changed about it. Its words stay until it is read again, unless it won't be.
    pub fn update(&mut self, id: i64, entry: &Entry) -> rusqlite::Result<()> {
        self.begin()?;
        let stamp = entry.stamp;
        self.db
            .prepare_cached(
                "UPDATE file SET parent = ?2, name = ?3, kind = ?4, size = ?5, mtime = ?6, ctime = ?7, ino = ?8,
                 state = ?9, early = ?10, due = ?11, tries = 0 WHERE id = ?1",
            )?
            .execute(params![
                id,
                entry.parent,
                entry.name.as_bytes(),
                i64::from(entry.kind.code()),
                stamp.size,
                stamp.mtime,
                stamp.ctime,
                stamp.ino,
                entry.state as i64,
                i64::from(entry.is_early),
                entry.due,
            ])?;
        if entry.state == State::Name {
            self.forget_words(id)?;
        }
        self.changes.push(entry.change(id));
        self.open_rows += 1;
        Ok(())
    }

    /// Read it again even if it is the same, as its name is among its words, too
    pub fn forget_hash(&mut self, id: i64) -> rusqlite::Result<()> {
        self.begin()?;
        self.db
            .execute("UPDATE file SET hash = 0 WHERE id = ?1", [id])?;
        Ok(())
    }

    fn forget_words(&mut self, id: i64) -> rusqlite::Result<()> {
        self.db
            .prepare_cached("DELETE FROM words WHERE rowid = ?1")?
            .execute([id])?;
        self.db
            .prepare_cached("DELETE FROM text WHERE id = ?1")?
            .execute([id])?;
        self.db
            .prepare_cached("DELETE FROM fact WHERE id = ?1")?
            .execute([id])?;
        self.db
            .prepare_cached("UPDATE file SET hash = 0, read = 0 WHERE id = ?1")?
            .execute([id])?;
        Ok(())
    }

    /// With all that is in it. Returns how many there were.
    pub fn remove(&mut self, id: i64) -> rusqlite::Result<usize> {
        self.begin()?;
        let mut left = vec![id];
        let mut count = 0;
        while let Some(id) = left.pop() {
            {
                let mut find = self
                    .db
                    .prepare_cached("SELECT id FROM file WHERE parent = ?1")?;
                let inside = find.query_map([id], |r| r.get::<_, i64>(0))?;
                left.extend(inside.collect::<rusqlite::Result<Vec<_>>>()?);
            }
            self.forget_words(id)?;
            self.db
                .prepare_cached("DELETE FROM file WHERE id = ?1")?
                .execute([id])?;
            self.changes.push(Change { id, new: None });
            self.open_rows += 1;
            count += 1;
        }
        Ok(count)
    }

    /// The next file to read. `since` leaves out those that were changed before, in nanoseconds.
    pub fn next(&self, now: i64, since: Option<i64>) -> rusqlite::Result<Option<Row>> {
        // One that is due in a year is from a clock that was wrong.
        let text = format!(
            "SELECT {ROW} FROM file WHERE state = 1 AND (due <= ?1 OR due > ?1 + 3600) AND mtime >= ?2
             ORDER BY early DESC, mtime DESC LIMIT 1"
        );
        let mut find = self.db.prepare_cached(&text)?;
        find.query_row([now, since.unwrap_or(i64::MIN)], row)
            .optional()
    }

    /// When there will be one, in seconds since 1970
    pub fn next_due(&self) -> rusqlite::Result<Option<i64>> {
        self.db
            .query_row("SELECT min(due) FROM file WHERE state = 1", [], |r| {
                r.get(0)
            })
    }

    /// It is the same as when it was read.
    pub fn is_same(&mut self, id: i64, now: i64) -> rusqlite::Result<()> {
        self.begin()?;
        self.db.execute(
            "UPDATE file SET state = 2, read = ?2 WHERE id = ?1",
            [id, now],
        )?;
        self.open_rows += 1;
        Ok(())
    }

    pub fn is_missing(&mut self, id: i64, reader: Reader) -> rusqlite::Result<()> {
        self.begin()?;
        self.db.execute(
            "UPDATE file SET state = 4, reader = ?2 WHERE id = ?1",
            [id, reader.stamp()],
        )?;
        self.open_rows += 1;
        Ok(())
    }

    /// What was in it
    pub fn store(
        &mut self,
        row: &Row,
        reader: Reader,
        found: &Extract,
        hash: i64,
        now: i64,
    ) -> rusqlite::Result<()> {
        self.begin()?;
        self.forget_words(row.id)?;
        let name = String::from_utf8_lossy(&row.name);
        // With the name, so that one word can be there and another one in the text
        let title = for_index(&format!("{name}\n{}", found.title));
        let author = for_index(&found.author);
        let body = for_index(&found.text);
        self.db
            .prepare_cached("INSERT INTO words(rowid, title, author, body) VALUES(?1, ?2, ?3, ?4)")?
            .execute(params![row.id, title, author, body])?;
        if found.has_facts() {
            self.db
                .prepare_cached("INSERT INTO fact VALUES(?1, ?2, ?3, ?4, ?5, ?6)")?
                .execute(params![
                    row.id,
                    found.title,
                    found.author,
                    found.seconds,
                    found.taken,
                    found.camera
                ])?;
        }
        if reader.keeps_text() && !found.text.is_empty() {
            self.db
                .prepare_cached("INSERT INTO text VALUES(?1, ?2)")?
                .execute(params![row.id, pack(&found.text)])?;
        }
        self.db
            .prepare_cached(
                "UPDATE file SET state = 2, read = ?2, reader = ?3, hash = ?4, tries = 0 WHERE id = ?1",
            )?
            .execute(params![row.id, now, reader.stamp(), hash])?;
        self.open_rows += 1;
        self.open_bytes += body.len();
        Ok(())
    }

    pub fn counts(&self) -> rusqlite::Result<Counts> {
        let count = |text: &str| self.db.query_row(text, [], |r| r.get::<_, i64>(0));
        Ok(Counts {
            files: count("SELECT count(*) FROM file")?,
            waiting: count("SELECT count(*) FROM file WHERE state = 1")?,
            failed: count("SELECT count(*) FROM file WHERE state = 3")?,
        })
    }

    /// Files that nobody could read
    pub fn failed(&self, most: i64) -> rusqlite::Result<Vec<PathBuf>> {
        let mut find = self
            .db
            .prepare("SELECT id FROM file WHERE state = 3 LIMIT ?1")?;
        let all: Vec<i64> = find
            .query_map([most], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        let paths = all
            .into_iter()
            .filter_map(|i| crate::names::path_of(&self.db, i).transpose());
        paths.collect()
    }

    pub fn bytes(&self) -> u64 {
        let mut path = path_in(&self.folder).into_os_string();
        let main = fs::metadata(&path).map_or(0, |m| m.len());
        path.push("-wal");
        main + fs::metadata(path).map_or(0, |m| m.len())
    }

    /// Stop reading all files, and forget what was in them
    pub fn forget_contents(&mut self) -> rusqlite::Result<()> {
        self.begin()?;
        self.db.execute("DELETE FROM text", [])?;
        self.db.execute("DELETE FROM fact", [])?;
        // Only the whole table can be emptied at once.
        self.db
            .execute("INSERT INTO words(words) VALUES('delete-all')", [])?;
        self.db.execute(
            "UPDATE file SET state = 0, hash = 0, read = 0, tries = 0 WHERE state IN (1, 2, 3, 4)",
            [],
        )?;
        self.commit()?;
        self.shrink()
    }

    /// Tidy a bit. Returns whether there was something to do.
    pub fn tidy(&mut self) -> rusqlite::Result<bool> {
        self.merge(200)
    }

    fn merge(&mut self, pages: i64) -> rusqlite::Result<bool> {
        let before = self.db.total_changes();
        self.db.execute(
            "INSERT INTO words(words, rank) VALUES('merge', ?1)",
            [pages],
        )?;
        Ok(self.db.total_changes() - before >= 2)
    }

    /// Words of files that are gone stay in the index until its parts are merged. If someone doesn't want them there, that is
    /// now. `rest` is called in between, and can stop it.
    pub fn erase(&mut self, mut rest: impl FnMut() -> bool) -> rusqlite::Result<bool> {
        self.commit()?;
        for _ in 0..100_000 {
            if !self.merge(-500)? {
                self.shrink()?;
                return Ok(true);
            }
            if !rest() {
                return Ok(false);
            }
        }
        Ok(false)
    }

    /// Write everything into the file itself, and empty the log, where old words could be, too
    pub fn shrink(&mut self) -> rusqlite::Result<()> {
        self.commit()?;
        self.db
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
    }
}

pub fn pack(text: &str) -> Vec<u8> {
    let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    // Writing to memory doesn't fail.
    let _ = packed.write_all(text.as_bytes());
    packed.finish().unwrap_or_default()
}

pub fn unpack(packed: &[u8]) -> String {
    let mut text = Vec::new();
    let unpacked = flate2::read::ZlibDecoder::new(packed);
    let _ = unpacked.take(4 << 20).read_to_end(&mut text);
    String::from_utf8_lossy(&text).into_owned()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn folder(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("byo-search-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn entry(parent: i64, name: &str) -> Entry<'_> {
        Entry {
            parent,
            name: OsStr::new(name),
            kind: Kind::of_file(name),
            stamp: Stamp {
                mtime: 5,
                ..Stamp::default()
            },
            state: State::Waiting,
            is_early: false,
            due: 0,
            depth: 2,
        }
    }

    fn text(text: &str) -> Extract {
        Extract {
            text: text.into(),
            ..Extract::default()
        }
    }

    fn find(index: &Index, words: &str) -> Vec<i64> {
        let mut find = index
            .db()
            .prepare("SELECT rowid FROM words WHERE words MATCH ?1")
            .unwrap();
        find.query_map([words], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    #[test]
    fn keeps_words_and_forgets_them() {
        let folder = folder("db");
        let mut index = Index::open(&folder, false).unwrap();
        let root = index.root(Path::new("/home/ana")).unwrap();
        let file = index.add(&entry(root, "旅行.txt")).unwrap();
        let row = index.next(1, None).unwrap().unwrap();
        assert_eq!(row.id, file);
        index
            .store(
                &row,
                Reader::Html,
                &text("Quetzalcoatl 東京都 straße"),
                7,
                1,
            )
            .unwrap();
        for words in ["\"quetz\"*", "\"京都\"", "\"旅行\"", "\"strasse\""] {
            assert_eq!(find(&index, words), [file], "{words}");
        }
        assert_eq!(index.next(1, None).unwrap(), None);
        // As it is after an end that wasn't expected
        index.commit().unwrap();
        drop(index);
        let mut index = Index::open(&folder, false).unwrap();
        assert_eq!(index.root(Path::new("/home/ana")).unwrap(), root);
        assert_eq!(find(&index, "\"quetzalcoatl\""), [file]);

        // Nothing of it may stay on the disk.
        index.remove(file).unwrap();
        assert!(index.erase(|| true).unwrap());
        index.close();
        assert!(!folder.join("in-use").exists());
        let bytes = fs::read(path_in(&folder)).unwrap();
        assert!(memchr::memmem::find(&bytes, b"quetzalcoatl").is_none());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn makes_a_broken_one_again() {
        let folder = folder("broken");
        fs::write(path_in(&folder), vec![b'x'; 10_000]).unwrap();
        let mut index = Index::open(&folder, false).unwrap();
        index.root(Path::new("/a")).unwrap();
        index.commit().unwrap();
        assert_eq!(index.counts().unwrap().files, 1);
        // Another folder than before
        index.root(Path::new("/b")).unwrap();
        assert_eq!(index.counts().unwrap().files, 1);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_file_that_ends_us_is_left_alone() {
        let folder = folder("blame");
        let mut index = Index::open(&folder, false).unwrap();
        let root = index.root(Path::new("/a")).unwrap();
        let file = index.add(&entry(root, "bad.txt")).unwrap();
        index.commit().unwrap();
        for _ in 0..6 {
            assert_eq!(index.row(file).unwrap().unwrap().state, State::Waiting);
            index.set_trying(Some(file));
            drop(index);
            index = Index::open(&folder, false).unwrap();
        }
        assert_eq!(index.row(file).unwrap().unwrap().state, State::Failed);
        index.update(file, &entry(root, "bad.txt")).unwrap();
        assert_eq!(index.row(file).unwrap().unwrap().state, State::Waiting);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_order() {
        let folder = folder("order");
        let mut index = Index::open(&folder, false).unwrap();
        let root = index.root(Path::new("/a")).unwrap();
        let old = index.add(&entry(root, "old.txt")).unwrap();
        let stamp = Stamp {
            mtime: 9,
            ..Stamp::default()
        };
        let new = index
            .add(&Entry {
                stamp,
                ..entry(root, "new.txt")
            })
            .unwrap();
        let early = index
            .add(&Entry {
                is_early: true,
                ..entry(root, "early.txt")
            })
            .unwrap();
        let later = index
            .add(&Entry {
                due: 100,
                ..entry(root, "later.txt")
            })
            .unwrap();
        let mut order = Vec::new();
        while let Some(row) = index.next(50, None).unwrap() {
            order.push(row.id);
            index.is_same(row.id, 50).unwrap();
        }
        assert_eq!(order, [early, new, old]);
        assert_eq!(index.next_due().unwrap(), Some(100));
        assert_eq!(index.next(200, None).unwrap().unwrap().id, later);
        assert_eq!(index.next(200, Some(50)).unwrap(), None);
        fs::remove_dir_all(folder).unwrap();
    }
}

//! `messages.db`: everything that was written or done, what of it still has to go to which device, and what follows from
//! it, such as the text of a message after it was edited. Only what follows is ever changed.
//!
//! What others send has been checked before it gets here.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use rusqlite::{Connection, OptionalExtension as _, Result, params};

use crate::id::Id;
use crate::order::{self, Conflict, Node};
use crate::wire::{Event, File, LARGEST, MOST_EVENTS, Page, Place, Read, What};

const SCHEMA: i64 = 1;

const TABLES: &str = "
CREATE TABLE about(key TEXT PRIMARY KEY, value) WITHOUT ROWID;
CREATE TABLE talk(id TEXT PRIMARY KEY, muted INTEGER NOT NULL DEFAULT 0, pinned INTEGER NOT NULL DEFAULT 0) WITHOUT ROWID;
CREATE TABLE audience(id INTEGER PRIMARY KEY, people TEXT NOT NULL UNIQUE);
CREATE TABLE event(
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    device TEXT NOT NULL,
    counter INTEGER NOT NULL,
    talk TEXT NOT NULL,
    author TEXT NOT NULL,
    claimed INTEGER NOT NULL,
    received INTEGER NOT NULL,
    eff INTEGER NOT NULL DEFAULT 0,
    kind INTEGER NOT NULL,
    about TEXT NOT NULL DEFAULT '',
    body TEXT NOT NULL,
    print TEXT NOT NULL,
    audience INTEGER NOT NULL,
    text TEXT NOT NULL DEFAULT '',
    edited INTEGER NOT NULL DEFAULT 0,
    gone INTEGER NOT NULL DEFAULT 0);
CREATE INDEX event_order ON event(talk, kind, eff, device, counter);
CREATE INDEX event_talk ON event(talk);
CREATE INDEX event_about ON event(about) WHERE about <> '';
CREATE INDEX event_device ON event(device, counter);
CREATE TABLE link(parent TEXT NOT NULL, child TEXT NOT NULL, PRIMARY KEY(parent, child)) WITHOUT ROWID;
CREATE INDEX link_child ON link(child);
CREATE TABLE conflict(talk TEXT NOT NULL, ahead TEXT NOT NULL, behind TEXT NOT NULL, PRIMARY KEY(talk, ahead, behind)) WITHOUT ROWID;
CREATE TABLE reaction(
    message TEXT NOT NULL, place INTEGER NOT NULL, person TEXT NOT NULL, sign TEXT NOT NULL,
    PRIMARY KEY(message, place)) WITHOUT ROWID;
CREATE TABLE file(message TEXT NOT NULL, n INTEGER NOT NULL, path TEXT NOT NULL, PRIMARY KEY(message, n)) WITHOUT ROWID;
CREATE TABLE outbox(
    event TEXT NOT NULL, person TEXT NOT NULL, device TEXT NOT NULL,
    state INTEGER NOT NULL DEFAULT 0, tries INTEGER NOT NULL DEFAULT 0, next INTEGER NOT NULL DEFAULT 0,
    since INTEGER NOT NULL, reason TEXT NOT NULL DEFAULT '',
    PRIMARY KEY(event, person, device)) WITHOUT ROWID;
CREATE INDEX outbox_due ON outbox(device, state);
CREATE TABLE errand(device TEXT NOT NULL, kind TEXT NOT NULL, key TEXT NOT NULL, value TEXT NOT NULL, PRIMARY KEY(device, kind, key)) WITHOUT ROWID;
CREATE TABLE mark(talk TEXT NOT NULL, person TEXT NOT NULL, message TEXT NOT NULL DEFAULT '', pending TEXT NOT NULL DEFAULT '', PRIMARY KEY(talk, person)) WITHOUT ROWID;
CREATE INDEX mark_pending ON mark(pending) WHERE pending <> '';
CREATE TABLE sync(device TEXT PRIMARY KEY, epoch TEXT NOT NULL, after INTEGER NOT NULL) WITHOUT ROWID;
CREATE TABLE held(id TEXT PRIMARY KEY, person TEXT NOT NULL, event TEXT NOT NULL, since INTEGER NOT NULL) WITHOUT ROWID;
CREATE VIRTUAL TABLE words USING fts5(text, content='', contentless_delete=1, tokenize='unicode61 remove_diacritics 2');
";

/// How many different reactions of one person, and in all, a message shows
const MOST_REACTIONS: usize = 20;
const MOST_REACTIONS_IN_ALL: usize = 1000;
const MOST_MARKS: i64 = 4000;

const TEXT: i64 = 0;
const EDIT: i64 = 1;
const DELETE: i64 = 2;
const REACT: i64 = 3;

/// How it is with the copy for one device
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(i64)]
pub enum Stage {
    Failed = -1,
    Waiting = 0,
    /// It is in the mailbox.
    Sent = 1,
    Delivered = 2,
}

impl Stage {
    fn from_code(code: i64) -> Self {
        match code {
            -1 => Self::Failed,
            1 => Self::Sent,
            2 => Self::Delivered,
            _ => Self::Waiting,
        }
    }
}

/// Where a message is in its conversation
pub type Spot = (i64, String, i64);

#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub id: String,
    pub talk: String,
    /// Nothing for oneself
    pub author: String,
    pub spot: Spot,
    pub claimed: i64,
    pub received: i64,
    pub text: String,
    pub files: Vec<File>,
    pub reply: Option<String>,
    pub is_edited: bool,
    pub is_gone: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Outgoing {
    pub person: String,
    pub device: String,
    pub state: Stage,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Added {
    New,
    /// It was there already.
    Known,
    /// There is another one with this ID.
    Taken,
}

/// Which messages of a conversation
#[derive(Debug, Clone, Default)]
pub enum Part {
    /// The newest ones
    #[default]
    Newest,
    /// Those right before this one
    Before(String),
    /// This one and all after it
    From(String),
}

pub struct Store {
    db: Connection,
    /// Conversations whose order has to be found again
    unsorted: BTreeSet<String>,
    /// Messages that something else is about
    stale: BTreeSet<String>,
}

fn people(all: &BTreeSet<String>) -> String {
    all.iter().map(String::as_str).collect::<Vec<_>>().join(" ")
}

fn bad(e: serde_json::Error) -> rusqlite::Error {
    rusqlite::Error::ToSqlConversionFailure(Box::new(e))
}

/// What is kept of an event, besides what has a column
#[derive(serde::Serialize, serde::Deserialize)]
struct Body {
    after: Vec<String>,
    what: What,
}

const MESSAGE: &str =
    "id, talk, author, eff, device, counter, claimed, received, text, body, edited, gone";

fn message(row: &rusqlite::Row) -> Result<Message> {
    let body: String = row.get(9)?;
    let (files, reply) = match serde_json::from_str::<Body>(&body).map(|b| b.what) {
        Ok(What::Text { files, reply, .. }) => (files, reply),
        _ => (Vec::new(), None),
    };
    Ok(Message {
        id: row.get(0)?,
        talk: row.get(1)?,
        author: row.get(2)?,
        spot: (row.get(3)?, row.get(4)?, row.get(5)?),
        claimed: row.get(6)?,
        received: row.get(7)?,
        text: row.get(8)?,
        files,
        reply,
        is_edited: row.get(10)?,
        is_gone: row.get(11)?,
    })
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        Self::start(Connection::open(path)?)
    }

    pub fn in_memory() -> Result<Self> {
        Self::start(Connection::open_in_memory()?)
    }

    fn start(db: Connection) -> Result<Self> {
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        // What was deleted is overwritten, too.
        db.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = FULL; PRAGMA secure_delete = ON;",
        )?;
        let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        match version {
            0 => {
                let mut number = [0; 16];
                getrandom::fill(&mut number).expect("the system has random numbers");
                let epoch = blake3::hash(&number).to_hex()[..32].to_owned();
                let change = db.unchecked_transaction()?;
                change.execute_batch(TABLES)?;
                change.execute("INSERT INTO about VALUES('epoch', ?)", [epoch])?;
                change.execute_batch(&format!("PRAGMA user_version = {SCHEMA}"))?;
                change.commit()?;
            }
            SCHEMA => {}
            // It is from a newer version. Nobody may lose messages because of that.
            _ => return Err(rusqlite::Error::InvalidQuery),
        }
        Ok(Self {
            db,
            unsorted: BTreeSet::new(),
            stale: BTreeSet::new(),
        })
    }

    /// Do several things, or none of them. This can't be inside of itself.
    pub fn change<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.db.execute_batch("BEGIN IMMEDIATE")?;
        let result = f(self).and_then(|value| self.settle().map(|()| value));
        let result = result.and_then(|value| self.db.execute_batch("COMMIT").map(|()| value));
        if result.is_err() {
            self.unsorted.clear();
            self.stale.clear();
            let _ = self.db.execute_batch("ROLLBACK");
        }
        result
    }

    // -- Small things ---------------------------------------------------------------------------

    fn about<T: rusqlite::types::FromSql>(&self, key: &str) -> Result<Option<T>> {
        let get = |r: &rusqlite::Row| r.get(0);
        let query = "SELECT value FROM about WHERE key = ?";
        self.db.query_row(query, [key], get).optional()
    }

    fn set_about(&self, key: &str, value: impl rusqlite::ToSql) -> Result<()> {
        let query = "INSERT OR REPLACE INTO about VALUES(?, ?)";
        self.db.execute(query, params![key, value]).map(drop)
    }

    pub fn epoch(&self) -> Result<String> {
        Ok(self.about("epoch")?.unwrap_or_default())
    }

    /// A number for a new message. It is never used again, also if this is restored from a backup, as it isn't lower than
    /// the time.
    pub fn next_counter(&self, now: i64) -> Result<i64> {
        let last: i64 = self.about("counter")?.unwrap_or(0);
        let next = last.max(now - 1) + 1;
        self.set_about("counter", next)?;
        Ok(next)
    }

    /// Others have seen a message of ours with this number.
    pub fn raise_counter(&self, seen: i64) -> Result<()> {
        let last: i64 = self.about("counter")?.unwrap_or(0);
        if seen > last {
            self.set_about("counter", seen)?;
        }
        Ok(())
    }

    /// The last name of a person or group, for when they aren't known any more
    pub fn name(&self, id: &str) -> Result<Option<String>> {
        self.about(&format!("name:{id}"))
    }

    pub fn set_name(&self, id: &str, name: &str) -> Result<()> {
        if self.name(id)?.as_deref() != Some(name) {
            self.set_about(&format!("name:{id}"), name)?;
        }
        Ok(())
    }

    /// Whether a conversation is muted, and whether it is pinned
    pub fn flags(&self, talk: &str) -> Result<(bool, bool)> {
        let query = "SELECT muted, pinned FROM talk WHERE id = ?";
        let get = |r: &rusqlite::Row| Ok((r.get(0)?, r.get(1)?));
        Ok(self
            .db
            .query_row(query, [talk], get)
            .optional()?
            .unwrap_or_default())
    }

    pub fn set_flags(&self, talk: &str, (muted, pinned): (bool, bool)) -> Result<()> {
        let query = "INSERT OR REPLACE INTO talk VALUES(?, ?, ?)";
        self.db
            .execute(query, params![talk, muted, pinned])
            .map(drop)
    }

    // -- Events ---------------------------------------------------------------------------------

    /// Keep an event. `event.by` is who has written it, and `event.to` who has got it.
    pub fn add(&mut self, id: &Id, event: &Event, received: i64) -> Result<Added> {
        let print = event.print();
        let query = "SELECT print FROM event WHERE id = ?";
        let known: Option<String> = self
            .db
            .query_row(query, [&event.id], |r| r.get(0))
            .optional()?;
        if let Some(known) = known {
            return Ok(match known == print {
                true => Added::Known,
                false => Added::Taken,
            });
        }
        let talk = event.place.talk();
        let audience = self.audience_id(&event.to.iter().cloned().collect())?;
        let (kind, text) = match &event.what {
            What::Text { text, .. } => (TEXT, text.as_str()),
            What::Edit { .. } => (EDIT, ""),
            What::Delete { .. } => (DELETE, ""),
            What::React { .. } => (REACT, ""),
        };
        let about = event.what.of().unwrap_or_default();
        let body = Body {
            after: event.after.clone(),
            what: event.what.clone(),
        };
        let body = serde_json::to_string(&body).map_err(bad)?;
        self.db.prepare_cached(
            "INSERT INTO event(id, device, counter, talk, author, claimed, received, kind, about, body, print, audience, text)
             VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )?
        .execute(params![
            event.id, id.device, id.counter, talk, event.by, event.time, received, kind, about, body, print,
            audience, text
        ])?;
        let seq = self.db.last_insert_rowid();
        if kind == TEXT && !text.is_empty() {
            self.index(seq, text)?;
        }
        for parent in &event.after {
            if parent
                .parse::<Id>()
                .is_ok_and(|p| order::can_follow(id, &p))
            {
                let query = "INSERT OR IGNORE INTO link VALUES(?, ?)";
                self.db.execute(query, params![parent, event.id])?;
            }
        }
        if !self.unsorted.contains(&talk) && !self.place(id, event.time, &talk)? {
            self.unsorted.insert(talk);
        }
        match about {
            "" => _ = self.stale.insert(event.id.clone()),
            about => _ = self.stale.insert(about.to_owned()),
        }
        let query = "UPDATE mark SET message = pending, pending = '' WHERE pending = ?";
        self.db.execute(query, [&event.id])?;
        Ok(Added::New)
    }

    fn index(&self, seq: i64, text: &str) -> Result<()> {
        let query = "INSERT INTO words(rowid, text) VALUES(?, ?)";
        self.db.execute(query, params![seq, text]).map(drop)
    }

    fn audience_id(&self, all: &BTreeSet<String>) -> Result<i64> {
        let all = people(all);
        self.db
            .execute("INSERT OR IGNORE INTO audience(people) VALUES(?)", [&all])?;
        let query = "SELECT id FROM audience WHERE people = ?";
        self.db.query_row(query, [&all], |r| r.get(0))
    }

    /// Find the place of a new event without looking at all others. False if others have to move because of it.
    fn place(&self, id: &Id, claimed: i64, talk: &str) -> Result<bool> {
        let name = id.to_string();
        let query = "SELECT 1 FROM link JOIN event ON event.id = link.child WHERE link.parent = ? AND event.talk = ?";
        if self.db.prepare(query)?.exists(params![name, talk])? {
            return Ok(false);
        }
        let mut query = self.db.prepare_cached(
            "SELECT device, counter, claimed, eff FROM link JOIN event ON event.id = link.parent
             WHERE link.child = ? AND event.talk = ?",
        )?;
        let get = |r: &rusqlite::Row| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?));
        let parents = query.query_map(params![name, talk], get)?;
        let parents: Vec<(String, i64, i64, i64)> = parents.collect::<Result<_>>()?;
        let mut known = self.conflicts(talk)?;
        let before = known.len();
        for (device, counter, time, _) in &parents {
            known.extend(order::conflict(
                id,
                claimed,
                &Id::new(device, *counter),
                *time,
            ));
        }
        if known.len() > before {
            return Ok(false);
        }
        let is_trusted = !order::distrusted(&known).contains(&id.device);
        let time = order::time(claimed, is_trusted, parents.iter().map(|p| p.3));
        let query = "UPDATE event SET eff = ? WHERE id = ?";
        self.db.execute(query, params![time, name])?;
        Ok(true)
    }

    fn conflicts(&self, talk: &str) -> Result<BTreeSet<Conflict>> {
        let query = "SELECT ahead, behind FROM conflict WHERE talk = ?";
        let mut query = self.db.prepare_cached(query)?;
        let all = query.query_map([talk], |r| Ok((r.get(0)?, r.get(1)?)))?;
        all.collect()
    }

    /// Find the order of a whole conversation again.
    fn arrange(&self, talk: &str) -> Result<()> {
        let mut nodes = Vec::new();
        let mut places = BTreeMap::new();
        let mut old = Vec::new();
        {
            let query = "SELECT device, counter, claimed, eff FROM event WHERE talk = ?";
            let mut query = self.db.prepare(query)?;
            let mut rows = query.query([talk])?;
            while let Some(row) = rows.next()? {
                let id = Id {
                    device: row.get(0)?,
                    counter: row.get(1)?,
                };
                places.insert(id.to_string(), nodes.len());
                nodes.push(Node {
                    id,
                    claimed: row.get(2)?,
                    after: Vec::new(),
                });
                old.push(row.get::<_, i64>(3)?);
            }
            let query = "SELECT link.child, link.parent FROM event JOIN link ON link.child = event.id WHERE event.talk = ?";
            let mut query = self.db.prepare(query)?;
            let mut rows = query.query([talk])?;
            while let Some(row) = rows.next()? {
                let (child, parent): (String, String) = (row.get(0)?, row.get(1)?);
                if let (Some(node), Ok(parent)) = (places.get(&child), parent.parse()) {
                    nodes[*node].after.push(parent);
                }
            }
        }
        self.db
            .execute("DELETE FROM conflict WHERE talk = ?", [talk])?;
        for (ahead, behind) in order::conflicts(&nodes) {
            let query = "INSERT INTO conflict VALUES(?, ?, ?)";
            self.db.execute(query, params![talk, ahead, behind])?;
        }
        let times = order::arrange(&nodes);
        let mut query = self
            .db
            .prepare_cached("UPDATE event SET eff = ? WHERE id = ?")?;
        for ((node, time), old) in nodes.iter().zip(times).zip(old) {
            if time != old {
                query.execute(params![time, node.id.to_string()])?;
            }
        }
        Ok(())
    }

    /// Bring what follows from the events up to date. Until then, new ones have no place yet.
    pub fn settle(&mut self) -> Result<()> {
        for talk in std::mem::take(&mut self.unsorted) {
            self.arrange(&talk)?;
            // Of two edits, another one can be the last now.
            let query = "SELECT DISTINCT about FROM event WHERE talk = ? AND about <> ''";
            let mut query = self.db.prepare(query)?;
            let all = query.query_map([&talk], |r| r.get(0))?;
            self.stale.extend(all.collect::<Result<Vec<String>>>()?);
        }
        for id in std::mem::take(&mut self.stale) {
            self.refresh(&id)?;
        }
        Ok(())
    }

    /// What a message is after everything that was done to it
    fn refresh(&self, id: &str) -> Result<()> {
        let query =
            "SELECT seq, talk, author, body, text, gone FROM event WHERE id = ? AND kind = 0";
        type Found = (i64, String, String, String, String, bool);
        let found: Option<Found> = self
            .db
            .query_row(query, [id], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })
            .optional()?;
        let Some((seq, talk, author, body, old, was_gone)) = found else {
            return Ok(());
        };
        let body: Body = serde_json::from_str(&body).map_err(bad)?;
        let What::Text {
            mut text, reply, ..
        } = body.what
        else {
            return Ok(());
        };
        let (mut is_edited, mut is_gone) = (false, false);
        let mut signs: Vec<(String, String)> = Vec::new();
        {
            let mut query = self.db.prepare_cached(
                "SELECT author, body FROM event WHERE about = ? AND talk = ? ORDER BY eff, device, counter",
            )?;
            let mut rows = query.query(params![id, talk])?;
            while let Some(row) = rows.next()? {
                let (by, body): (String, String) = (row.get(0)?, row.get(1)?);
                let Ok(body) = serde_json::from_str::<Body>(&body) else {
                    continue;
                };
                match body.what {
                    What::Edit { text: new, .. } if by == author => (text, is_edited) = (new, true),
                    What::Delete { .. } if by == author => is_gone = true,
                    What::React { with, gone, .. } => {
                        signs.retain(|s| *s != (by.clone(), with.clone()));
                        let count = signs.iter().filter(|(p, _)| *p == by).count();
                        if !gone && count < MOST_REACTIONS && signs.len() < MOST_REACTIONS_IN_ALL {
                            signs.push((by, with));
                        }
                    }
                    _ => {}
                }
            }
        }
        if is_gone {
            (text, is_edited) = (String::new(), false);
            signs.clear();
            self.wipe(
                id,
                &author,
                Body {
                    after: body.after,
                    what: What::Text {
                        text: String::new(),
                        files: Vec::new(),
                        reply,
                    },
                },
            )?;
        }
        if text != old || is_gone != was_gone {
            self.db
                .execute("DELETE FROM words WHERE rowid = ?", [seq])?;
            if !text.is_empty() {
                self.index(seq, &text)?;
            }
        }
        let query = "UPDATE event SET text = ?, edited = ?, gone = ? WHERE id = ?";
        self.db
            .execute(query, params![text, is_edited, is_gone, id])?;
        self.db
            .execute("DELETE FROM reaction WHERE message = ?", [id])?;
        for (place, (person, sign)) in (0_i64..).zip(signs) {
            let query = "INSERT INTO reaction VALUES(?, ?, ?, ?)";
            self.db.execute(query, params![id, place, person, sign])?;
        }
        Ok(())
    }

    /// Nothing of what a message was stays, also not in its older versions.
    fn wipe(&self, id: &str, author: &str, body: Body) -> Result<()> {
        let body = serde_json::to_string(&body).map_err(bad)?;
        let query = "UPDATE event SET body = ? WHERE id = ?";
        self.db.execute(query, params![body, id])?;
        self.db
            .execute("DELETE FROM file WHERE message = ?", [id])?;
        let mut edits = self
            .db
            .prepare("SELECT id, body FROM event WHERE about = ? AND kind = 1 AND author = ?")?;
        let edits = edits.query_map([id, author], |r| Ok((r.get(0)?, r.get(1)?)))?;
        for (edit, body) in edits.collect::<Result<Vec<(String, String)>>>()? {
            let Ok(mut body) = serde_json::from_str::<Body>(&body) else {
                continue;
            };
            if let What::Edit { text, .. } = &mut body.what {
                text.clear();
            }
            let body = serde_json::to_string(&body).map_err(bad)?;
            self.db.execute(query, params![body, edit])?;
        }
        Ok(())
    }

    /// The newest events that nothing comes after yet
    pub fn heads(&self, talk: &str, most: usize) -> Result<Vec<String>> {
        // Only the last ones are looked at. An older one that nothing comes after is rare, and it does no harm to miss it.
        let mut query = self.db.prepare_cached(
            "SELECT id FROM (SELECT id, eff, device, counter FROM event WHERE talk = ?1 ORDER BY seq DESC LIMIT 300) AS e
             WHERE NOT EXISTS (SELECT 1 FROM link JOIN event AS c ON c.id = link.child WHERE link.parent = e.id AND c.talk = ?1)
             ORDER BY eff DESC, device DESC, counter DESC LIMIT ?2",
        )?;
        let all = query.query_map(params![talk, most as i64], |r| r.get(0))?;
        all.collect()
    }

    pub fn event(&self, id: &str) -> Result<Option<Event>> {
        let query = "SELECT event.id, talk, claimed, author, people, body FROM event
             JOIN audience ON audience.id = event.audience WHERE event.id = ?";
        let found = self.db.query_row(query, [id], Self::as_event).optional()?;
        Ok(found.flatten())
    }

    fn as_event(row: &rusqlite::Row) -> Result<Option<Event>> {
        let (talk, body): (String, String) = (row.get(1)?, row.get(5)?);
        let people: String = row.get(4)?;
        let body = serde_json::from_str::<Body>(&body).ok();
        let (Some(place), Some(body)) = (Place::of(&talk), body) else {
            return Ok(None);
        };
        Ok(Some(Event {
            id: row.get(0)?,
            place,
            time: row.get(2)?,
            after: body.after,
            by: row.get(3)?,
            to: people.split_whitespace().map(str::to_owned).collect(),
            what: body.what,
        }))
    }

    /// The highest number that a device has used, as far as we know
    pub fn highest(&self, device: &str) -> Result<i64> {
        let query = "SELECT MAX(counter) FROM event WHERE device = ?";
        let highest: Option<i64> = self.db.query_row(query, [device], |r| r.get(0))?;
        Ok(highest.unwrap_or(0))
    }

    // -- For own devices ------------------------------------------------------------------------

    pub fn page(&self, after: i64) -> Result<Page> {
        let mut page = Page {
            epoch: self.epoch()?,
            next: after,
            ..Page::default()
        };
        let mut query = self.db.prepare_cached(
            "SELECT event.id, talk, claimed, author, people, body, seq FROM event
             JOIN audience ON audience.id = event.audience WHERE seq > ? ORDER BY seq LIMIT ?",
        )?;
        let mut rows = query.query(params![after, MOST_EVENTS as i64 + 1])?;
        let mut size = 0;
        while let Some(row) = rows.next()? {
            let event = Self::as_event(row)?;
            size += event.as_ref().map_or(0, Event::size);
            if page.events.len() == MOST_EVENTS || size > LARGEST && !page.events.is_empty() {
                page.more = true;
                break;
            }
            page.next = row.get(6)?;
            page.events.extend(event);
        }
        if !page.more {
            page.read = self.all_marks()?;
        }
        Ok(page)
    }

    fn all_marks(&self) -> Result<Vec<Read>> {
        let query = "SELECT talk, person, message FROM mark WHERE message <> '' LIMIT ?";
        let mut query = self.db.prepare(query)?;
        let all = query.query_map([MOST_MARKS], |r| {
            let talk: String = r.get(0)?;
            let (by, to) = (r.get(1)?, r.get(2)?);
            Ok(Place::of(&talk).map(|place| Read { place, to, by }))
        })?;
        all.filter_map(Result::transpose).collect()
    }

    /// How far we have what another device of ours has
    pub fn since(&self, device: &str) -> Result<(String, i64)> {
        let query = "SELECT epoch, after FROM sync WHERE device = ?";
        let get = |r: &rusqlite::Row| Ok((r.get(0)?, r.get(1)?));
        Ok(self
            .db
            .query_row(query, [device], get)
            .optional()?
            .unwrap_or_default())
    }

    pub fn set_since(&self, device: &str, epoch: &str, after: i64) -> Result<()> {
        let query = "INSERT OR REPLACE INTO sync VALUES(?, ?, ?)";
        self.db
            .execute(query, params![device, epoch, after])
            .map(drop)
    }

    // -- Messages -------------------------------------------------------------------------------

    pub fn message(&self, id: &str) -> Result<Option<Message>> {
        let query = format!("SELECT {MESSAGE} FROM event WHERE id = ? AND kind = 0");
        self.db.query_row(&query, [id], message).optional()
    }

    /// Messages of a conversation, the oldest first, and whether there are older ones than these
    pub fn messages(&self, talk: &str, part: &Part, most: usize) -> Result<(Vec<Message>, bool)> {
        let lowest = (i64::MIN, String::new(), 0);
        let highest = (i64::MAX, String::new(), 0);
        let spot = |id: &String| Ok::<_, rusqlite::Error>(self.message(id)?.map(|m| m.spot));
        let (from, to) = match part {
            Part::Newest => (lowest, highest),
            Part::Before(id) => (lowest, spot(id)?.unwrap_or(highest)),
            Part::From(id) => (spot(id)?.unwrap_or(lowest), highest),
        };
        let query = format!(
            "SELECT {MESSAGE} FROM event WHERE talk = ? AND kind = 0
             AND (eff, device, counter) >= (?, ?, ?) AND (eff, device, counter) < (?, ?, ?)
             ORDER BY eff DESC, device DESC, counter DESC LIMIT ?"
        );
        let mut query = self.db.prepare_cached(&query)?;
        let most = most as i64;
        let all = query.query_map(
            params![talk, from.0, from.1, from.2, to.0, to.1, to.2, most],
            message,
        )?;
        let mut all: Vec<Message> = all.collect::<Result<_>>()?;
        all.reverse();
        let is_more = match all.first() {
            Some(first) => self.has_before(talk, &first.spot)?,
            None => false,
        };
        Ok((all, is_more))
    }

    fn has_before(&self, talk: &str, spot: &Spot) -> Result<bool> {
        let query = "SELECT 1 FROM event WHERE talk = ? AND kind = 0 AND (eff, device, counter) < (?, ?, ?) LIMIT 1";
        self.db
            .prepare_cached(query)?
            .exists(params![talk, spot.0, spot.1, spot.2])
    }

    pub fn last(&self, talk: &str) -> Result<Option<Message>> {
        Ok(self.messages(talk, &Part::Newest, 1)?.0.pop())
    }

    /// The conversations that have messages
    pub fn talks(&self) -> Result<Vec<String>> {
        let mut query = self
            .db
            .prepare("SELECT DISTINCT talk FROM event WHERE kind = 0")?;
        let all = query.query_map([], |r| r.get(0))?;
        all.collect()
    }

    /// Messages with all of these words, the newest first, or only those of one conversation
    pub fn search(&self, text: &str, talk: Option<&str>, most: usize) -> Result<Vec<Message>> {
        // Each word is in quotes, so nothing in it is an operator. The last one may still be typed.
        let words = text.split_whitespace().take(20);
        let words = words
            .map(|w| w.replace('"', ""))
            .filter(|w| w.contains(char::is_alphanumeric));
        let words: Vec<_> = words.map(|w| format!("\"{w}\"*")).collect();
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let query = format!(
            "SELECT {MESSAGE} FROM event WHERE seq IN (SELECT rowid FROM words WHERE words MATCH ?1)
             AND gone = 0 AND (?2 = '' OR talk = ?2) ORDER BY eff DESC, device DESC, counter DESC LIMIT ?3"
        );
        let mut query = self.db.prepare_cached(&query)?;
        let (words, talk) = (words.join(" "), talk.unwrap_or_default());
        let all = query.query_map(params![words, talk, most as i64], message)?;
        all.collect()
    }

    /// Who has reacted with what, in the order in which they did
    pub fn reactions(&self, id: &str) -> Result<Vec<(String, String)>> {
        let query = "SELECT person, sign FROM reaction WHERE message = ? ORDER BY place";
        let mut query = self.db.prepare_cached(query)?;
        let all = query.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        all.collect()
    }

    /// Messages with files, the newest first
    pub fn with_files(&self, talk: &str, most: usize) -> Result<Vec<Message>> {
        let query = format!(
            "SELECT {MESSAGE} FROM event WHERE talk = ? AND kind = 0 AND gone = 0
             AND json_array_length(body, '$.what.text.files') > 0
             ORDER BY eff DESC, device DESC, counter DESC LIMIT ?"
        );
        let mut query = self.db.prepare_cached(&query)?;
        let all = query.query_map(params![talk, most as i64], message)?;
        all.collect()
    }

    pub fn paths(&self, message: &str) -> Result<BTreeMap<i64, String>> {
        let mut query = self
            .db
            .prepare_cached("SELECT n, path FROM file WHERE message = ?")?;
        let all = query.query_map([message], |r| Ok((r.get(0)?, r.get(1)?)))?;
        all.collect()
    }

    pub fn set_path(&self, message: &str, n: i64, path: &str) -> Result<()> {
        let query = "INSERT OR REPLACE INTO file VALUES(?, ?, ?)";
        self.db.execute(query, params![message, n, path]).map(drop)
    }

    // -- Who has read what ----------------------------------------------------------------------

    /// Someone has read up to a message. False if they had read more already.
    pub fn mark(&self, talk: &str, person: &str, id: &str) -> Result<bool> {
        let query = "INSERT OR IGNORE INTO mark(talk, person) VALUES(?, ?)";
        self.db.execute(query, params![talk, person])?;
        let new = self.message(id)?;
        if new.is_none() {
            // It isn't here yet, and may never be.
            let query = "UPDATE mark SET pending = ? WHERE talk = ? AND person = ?";
            self.db.execute(query, params![id, talk, person])?;
            return Ok(false);
        }
        let new = new.filter(|m| m.talk == talk);
        let old = self.read_to(talk)?.remove(person);
        let Some(new) = new.filter(|m| old.is_none_or(|old| old < m.spot)) else {
            return Ok(false);
        };
        let query = "UPDATE mark SET message = ? WHERE talk = ? AND person = ?";
        self.db.execute(query, params![new.id, talk, person])?;
        Ok(true)
    }

    /// How far everyone has read
    pub fn read_to(&self, talk: &str) -> Result<BTreeMap<String, Spot>> {
        let mut query = self.db.prepare_cached(
            "SELECT person, eff, device, counter FROM mark JOIN event ON event.id = mark.message WHERE mark.talk = ?",
        )?;
        let all = query.query_map([talk], |r| {
            Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?)))
        })?;
        all.collect()
    }

    /// How many messages of others one hasn't read, and which is the first
    pub fn unread(&self, talk: &str) -> Result<(i64, Option<String>)> {
        let spot = self.read_to(talk)?.remove("");
        let spot = spot.unwrap_or((i64::MIN, String::new(), 0));
        let query = "SELECT id, COUNT(*) OVER () FROM event WHERE talk = ? AND kind = 0 AND gone = 0 AND author <> ''
             AND (eff, device, counter) > (?, ?, ?) ORDER BY eff, device, counter LIMIT 1";
        let get = |r: &rusqlite::Row| Ok((r.get(1)?, Some(r.get(0)?)));
        let found = self
            .db
            .query_row(query, params![talk, spot.0, spot.1, spot.2], get);
        Ok(found.optional()?.unwrap_or((0, None)))
    }

    // -- What still has to go out ---------------------------------------------------------------

    pub fn post(&self, event: &str, person: &str, device: &str, now: i64) -> Result<()> {
        let query = "INSERT OR IGNORE INTO outbox(event, person, device, since) VALUES(?, ?, ?, ?)";
        self.db
            .execute(query, params![event, person, device, now])
            .map(drop)
    }

    /// What can go to a device now, the oldest first. If it is there, that is also what is still in its mailbox.
    pub fn due(&self, device: &str, is_direct: bool, now: i64) -> Result<Vec<Event>> {
        let mut query = self.db.prepare_cached(
            "SELECT event.id, talk, claimed, author, people, body FROM outbox JOIN event ON event.id = outbox.event
             JOIN audience ON audience.id = event.audience
             WHERE outbox.device = ? AND outbox.state BETWEEN 0 AND ? AND outbox.next <= ? ORDER BY event.seq LIMIT ?",
        )?;
        let highest = i64::from(is_direct);
        let mut rows = query.query(params![device, highest, now, MOST_EVENTS as i64])?;
        let (mut all, mut size) = (Vec::new(), 0);
        while let Some(row) = rows.next()? {
            let Some(event) = Self::as_event(row)? else {
                continue;
            };
            size += event.size();
            if size > LARGEST && !all.is_empty() {
                break;
            }
            all.push(event);
        }
        Ok(all)
    }

    /// Something has become of the copy for a device. What was delivered stays so.
    pub fn sent(
        &self,
        event: &str,
        device: &str,
        state: Stage,
        next: i64,
        reason: &str,
    ) -> Result<()> {
        self.db
            .prepare_cached(
                "UPDATE outbox SET state = ?, next = ?, reason = ?, tries = tries + 1
                 WHERE event = ? AND device = ? AND state < 2",
            )?
            .execute(params![state as i64, next, reason, event, device])
            .map(drop)
    }

    /// A device can be reached again, so nothing has to wait any longer.
    pub fn hurry(&self, device: &str) -> Result<()> {
        let query = "UPDATE outbox SET next = 0 WHERE device = ? AND state IN (0, 1)";
        self.db.execute(query, [device]).map(drop)
    }

    /// Try again what has failed.
    pub fn retry(&self, event: &str, now: i64) -> Result<usize> {
        let query = "UPDATE outbox SET state = 0, next = 0, tries = 0, since = ?, reason = '' WHERE event = ? AND state = -1";
        self.db.execute(query, params![now, event])
    }

    /// Give up what has waited for longer than this.
    pub fn give_up(&self, since: i64, reason: &str) -> Result<usize> {
        let query = "UPDATE outbox SET state = -1, reason = ? WHERE state = 0 AND since < ? AND person <> ''";
        let count = self.db.execute(query, params![reason, since])?;
        // Own devices get it with everything else later.
        let query = "DELETE FROM outbox WHERE person = '' AND since < ?";
        self.db.execute(query, [since])?;
        Ok(count)
    }

    pub fn copies(&self, event: &str) -> Result<Vec<Outgoing>> {
        let mut query = self.db.prepare_cached(
            "SELECT person, device, state, reason FROM outbox WHERE event = ? AND person <> '' ORDER BY person, device",
        )?;
        let all = query.query_map([event], |r| {
            Ok(Outgoing {
                person: r.get(0)?,
                device: r.get(1)?,
                state: Stage::from_code(r.get(2)?),
                reason: r.get(3)?,
            })
        })?;
        all.collect()
    }

    /// Events, people and conversations of all copies that aren't out yet, or only in a mailbox
    pub fn open_copies(&self) -> Result<Vec<(String, String, String, String)>> {
        let mut query = self.db.prepare(
            "SELECT outbox.event, outbox.person, outbox.device, event.talk FROM outbox
             JOIN event ON event.id = outbox.event WHERE outbox.state IN (0, 1)",
        )?;
        let all = query.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        all.collect()
    }

    pub fn drop_copy(&self, event: &str, person: &str, device: &str) -> Result<()> {
        let query = "DELETE FROM outbox WHERE event = ? AND person = ? AND device = ?";
        self.db
            .execute(query, params![event, person, device])
            .map(drop)
    }

    // -- Errands: what isn't a message, and only the last of it counts ---------------------------

    pub fn add_errand(&self, device: &str, kind: &str, key: &str, value: &str) -> Result<()> {
        let query = "INSERT OR REPLACE INTO errand VALUES(?, ?, ?, ?)";
        self.db
            .execute(query, params![device, kind, key, value])
            .map(drop)
    }

    pub fn errands(&self, device: &str, kind: &str) -> Result<Vec<(String, String)>> {
        let query = "SELECT key, value FROM errand WHERE device = ? AND kind = ? LIMIT ?";
        let mut query = self.db.prepare_cached(query)?;
        let all = query.query_map(params![device, kind, MOST_EVENTS as i64], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
        all.collect()
    }

    pub fn end_errand(&self, device: &str, kind: &str, key: &str, value: &str) -> Result<()> {
        let query = "DELETE FROM errand WHERE device = ? AND kind = ? AND key = ? AND value = ?";
        self.db
            .execute(query, params![device, kind, key, value])
            .map(drop)
    }

    /// Forget what is for devices that don't exist any more.
    pub fn keep_errands(&self, devices: &BTreeSet<&str>) -> Result<()> {
        let mut query = self.db.prepare("SELECT DISTINCT device FROM errand")?;
        let all = query.query_map([], |r| r.get(0))?;
        for device in all.collect::<Result<Vec<String>>>()? {
            if !devices.contains(device.as_str()) {
                self.db
                    .execute("DELETE FROM errand WHERE device = ?", [&device])?;
            }
        }
        Ok(())
    }

    /// All devices that something is there for
    pub fn wanted(&self) -> Result<BTreeSet<String>> {
        let query =
            "SELECT device FROM outbox WHERE state IN (0, 1) UNION SELECT device FROM errand";
        let mut query = self.db.prepare_cached(query)?;
        let all = query.query_map([], |r| r.get(0))?;
        all.collect()
    }

    // -- What can't be taken yet ----------------------------------------------------------------

    /// Hold an event of a person, unless there are too many already.
    pub fn hold(&self, event: &Event, person: &str, now: i64, most: i64) -> Result<bool> {
        let query = "SELECT COUNT(*) FROM held WHERE person = ?";
        let count: i64 = self.db.query_row(query, [person], |r| r.get(0))?;
        if count >= most {
            return Ok(false);
        }
        let json = serde_json::to_string(event).map_err(bad)?;
        let query = "INSERT OR IGNORE INTO held VALUES(?, ?, ?, ?)";
        self.db
            .execute(query, params![event.id, person, json, now])?;
        Ok(true)
    }

    /// All that is held, with who has sent it and since when, the oldest first
    pub fn held(&self) -> Result<Vec<(Event, String, i64)>> {
        let query = "SELECT event, person, since FROM held ORDER BY since, id";
        let mut query = self.db.prepare(query)?;
        let all = query.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        let all: Vec<(String, String, i64)> = all.collect::<Result<_>>()?;
        let all = all.into_iter().filter_map(|(event, person, since)| {
            Some((serde_json::from_str(&event).ok()?, person, since))
        });
        Ok(all.collect())
    }

    pub fn let_go(&self, id: &str) -> Result<()> {
        self.db
            .execute("DELETE FROM held WHERE id = ?", [id])
            .map(drop)
    }
}

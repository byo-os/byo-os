//! The names of all files, in memory. They are read from the index for the first question, and looked through as a whole:
//! that takes less than 50 ms for a million, finds any part of a name, and needs no index of its own.

use std::collections::{BinaryHeap, HashMap};
use std::path::Path;

use memchr::memmem;
use rusqlite::Connection;

use crate::kinds::Kind;
use crate::query::{Place, Query};
use crate::rank::{has_initials, of_name};
use crate::words::folded;

/// If more than that has changed since the names were read, they are read again.
const MOST_CHANGES: usize = 5000;

/// The deepest folder
const DEEPEST: usize = 128;

const NO_PARENT: u32 = u32::MAX;

struct Entry {
    id: i64,
    /// Where its folder is in the list
    parent: u32,
    /// Where its name begins
    start: u32,
    /// When it was changed, in days
    day: u16,
    kind: u8,
    depth: u8,
}

/// One that has changed since
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub id: i64,
    /// `None` if it is gone
    pub new: Option<Named>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Named {
    pub parent: i64,
    /// See [`folded`]
    pub name: String,
    pub kind: Kind,
    /// In days since 1970
    pub day: u16,
    /// The root has 1, and what is in it 2.
    pub depth: u8,
}

/// Something whose name fits
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Found {
    pub id: i64,
    /// From 0 to 1
    pub quality: f64,
    /// What is known without looking further
    pub score: f64,
}

#[derive(Default)]
pub struct Names {
    /// By their IDs
    entries: Vec<Entry>,
    /// All names, with a zero after each
    text: String,
    changes: HashMap<i64, Option<Named>>,
}

/// From nanoseconds
pub fn day_of(time: i64) -> u16 {
    let day = time.div_euclid(86_400_000_000_000);
    u16::try_from(day.max(0)).unwrap_or(u16::MAX)
}

impl Names {
    pub fn read(db: &Connection) -> rusqlite::Result<Self> {
        let mut names = Self::default();
        let mut parents: Vec<i64> = Vec::new();
        let mut all = db.prepare("SELECT id, parent, name, kind, mtime FROM file ORDER BY id")?;
        let mut rows = all.query([])?;
        while let Some(row) = rows.next()? {
            let name = row.get_ref(2)?.as_bytes().unwrap_or_default();
            // The root is a whole path, and nobody looks for it.
            let parent: i64 = row.get(1)?;
            let name = match parent {
                0 => String::new(),
                _ => folded(&String::from_utf8_lossy(name)),
            };
            let Ok(start) = u32::try_from(names.text.len()) else {
                break;
            };
            names.entries.push(Entry {
                id: row.get(0)?,
                parent: NO_PARENT,
                start,
                day: day_of(row.get(4)?),
                kind: Kind::from_code(row.get(3)?).code(),
                depth: 0,
            });
            parents.push(parent);
            names.text.push_str(&name);
            names.text.push('\0');
        }
        for (at, parent) in parents.into_iter().enumerate() {
            if let Some(found) = names.position(parent) {
                names.entries[at].parent = found as u32;
            }
        }
        names.measure();
        names.text.shrink_to_fit();
        names.entries.shrink_to_fit();
        Ok(names)
    }

    fn position(&self, id: i64) -> Option<usize> {
        self.entries.binary_search_by_key(&id, |e| e.id).ok()
    }

    /// Find out how deep each is. Most have a folder that is known already.
    fn measure(&mut self) {
        let mut way = Vec::new();
        for at in 0..self.entries.len() {
            let mut next = at;
            way.clear();
            while self.entries[next].depth == 0 && way.len() < DEEPEST {
                way.push(next);
                match self.entries[next].parent {
                    NO_PARENT => break,
                    parent => next = parent as usize,
                }
            }
            let mut depth = self.entries[next].depth;
            for &one in way.iter().rev() {
                depth = depth.saturating_add(1);
                self.entries[one].depth = depth;
            }
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Follow what has changed in the index. Returns whether it would be better to read it again.
    pub fn apply(&mut self, changes: Vec<Change>) -> bool {
        for change in changes {
            self.changes.insert(change.id, change.new);
        }
        self.changes.len() > MOST_CHANGES
    }

    fn name(&self, at: usize) -> &str {
        let start = self.entries[at].start as usize;
        let end = match self.entries.get(at + 1) {
            Some(next) => next.start as usize,
            None => self.text.len(),
        };
        self.text[start..end].trim_end_matches('\0')
    }

    /// The best ones for the words of a question, not in any order. `folder` is the ID of the one that they have to be in,
    /// and `today` a number of days, too.
    pub fn find(&self, query: &Query, folder: Option<i64>, today: u16, most: usize) -> Vec<Found> {
        if query.all.is_empty() || most == 0 {
            return Vec::new();
        }
        let mut best = Best::new(most);
        let mut within = Within::new(self, folder);
        let mut look = |at: usize, best: &mut Best| {
            let entry = &self.entries[at];
            if !self.changes.is_empty() && self.changes.contains_key(&entry.id) {
                return;
            }
            let kind = Kind::from_code(entry.kind.into());
            let Some(found) = judge(
                entry.id,
                self.name(at),
                kind,
                entry.day,
                entry.depth,
                query,
                today,
            ) else {
                return;
            };
            if best.would_take(found.score) && within.has(self, at) {
                best.add(found);
            }
        };
        // Only what has the longest word can have all of them.
        let sure = query.all.iter().filter(|g| g.len() == 1).map(|g| &g[0]);
        let needle = sure
            .filter(|t| t.place != Place::Person)
            .max_by_key(|t| t.plain.len());
        match needle {
            Some(needle) => {
                let mut at = 0;
                let mut after = 0;
                for start in memmem::find_iter(self.text.as_bytes(), needle.plain.as_bytes()) {
                    // The same name again
                    if start < after {
                        continue;
                    }
                    // One after the other is faster than looking for each, as nearly all fit a single letter.
                    let next = |at: usize| {
                        self.entries
                            .get(at + 1)
                            .map_or(usize::MAX, |e| e.start as usize)
                    };
                    while next(at) <= start {
                        at += 1;
                    }
                    after = next(at);
                    look(at, &mut best);
                }
            }
            None => (0..self.entries.len()).for_each(|at| look(at, &mut best)),
        }
        // First letters, if there isn't much else
        if let Some(initials) = initials(query)
            && !best.is_full()
        {
            for at in 0..self.entries.len() {
                let name = self.name(at);
                if has_initials(name, initials) && !name.contains(initials) {
                    look(at, &mut best);
                }
            }
        }
        for (id, new) in &self.changes {
            let Some(new) = new else {
                continue;
            };
            let found = judge(*id, &new.name, new.kind, new.day, new.depth, query, today);
            if let Some(found) = found
                && best.would_take(found.score)
                && within.has_new(self, new.parent)
            {
                best.add(found);
            }
        }
        best.0.into_iter().map(|w| w.0).collect()
    }
}

/// `br`, if that is all there is
fn initials(query: &Query) -> Option<&str> {
    let [group] = &query.all[..] else {
        return None;
    };
    let [term] = &group[..] else {
        return None;
    };
    let is_short = (2..=6).contains(&term.plain.len());
    (is_short && term.plain.chars().all(char::is_alphanumeric)).then_some(term.plain.as_str())
}

fn judge(
    id: i64,
    name: &str,
    kind: Kind,
    day: u16,
    depth: u8,
    query: &Query,
    today: u16,
) -> Option<Found> {
    if !query.filter.has_kind(kind) {
        return None;
    }
    let (quality, has_all) = of_name(name, query);
    if !has_all || quality <= 0.0 || query.not.iter().any(|t| name.contains(&t.plain)) {
        return None;
    }
    let facts = crate::rank::Facts {
        name: quality,
        age: f64::from(today.saturating_sub(day)),
        bonus: kind.bonus(),
        depth: u32::from(depth.saturating_sub(2)),
        ..Default::default()
    };
    Some(Found {
        id,
        quality,
        score: facts.score(),
    })
}

/// Whether something is in a folder, however deep. What was found out about folders is kept.
struct Within {
    folder: Option<i64>,
    known: HashMap<usize, bool>,
}

impl Within {
    fn new(names: &Names, folder: Option<i64>) -> Self {
        let mut known = HashMap::new();
        if let Some(at) = folder.and_then(|f| names.position(f)) {
            known.insert(at, true);
        }
        Self { folder, known }
    }

    fn has(&mut self, names: &Names, at: usize) -> bool {
        self.folder.is_none() || self.climb(names, names.entries[at].parent)
    }

    fn climb(&mut self, names: &Names, start: u32) -> bool {
        let mut way = Vec::new();
        let mut next = start;
        let is_in = loop {
            if next == NO_PARENT || way.len() >= DEEPEST {
                break false;
            }
            let at = next as usize;
            if let Some(known) = self.known.get(&at) {
                break *known;
            }
            way.push(at);
            next = match names.changes.get(&names.entries[at].id) {
                // It was moved.
                Some(Some(new)) => match names.position(new.parent) {
                    Some(parent) => parent as u32,
                    None => return self.has_new(names, new.parent),
                },
                Some(None) => break false,
                None => names.entries[at].parent,
            };
        };
        self.known.extend(way.into_iter().map(|at| (at, is_in)));
        is_in
    }

    /// For one whose folder may be new, too
    fn has_new(&mut self, names: &Names, mut parent: i64) -> bool {
        let Some(folder) = self.folder else {
            return true;
        };
        for _ in 0..DEEPEST {
            if parent == folder {
                return true;
            }
            match names.changes.get(&parent) {
                Some(Some(new)) => parent = new.parent,
                Some(None) => return false,
                None => {
                    let Some(at) = names.position(parent) else {
                        return false;
                    };
                    match names.entries[at].parent {
                        NO_PARENT => return false,
                        next => parent = names.entries[next as usize].id,
                    }
                }
            }
        }
        false
    }
}

/// Those with the highest scores. The worst of them is at the top.
struct Best(BinaryHeap<Worst>, usize);

struct Worst(Found);

impl PartialEq for Worst {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Worst {}

impl PartialOrd for Worst {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Worst {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        let order = other.0.score.total_cmp(&self.0.score);
        order.then(self.0.id.cmp(&other.0.id))
    }
}

impl Best {
    fn new(most: usize) -> Self {
        Self(BinaryHeap::with_capacity(most + 1), most)
    }

    fn is_full(&self) -> bool {
        self.0.len() >= self.1
    }

    fn would_take(&self, score: f64) -> bool {
        !self.is_full() || self.0.peek().is_some_and(|w| w.0.score < score)
    }

    fn add(&mut self, found: Found) {
        self.0.push(Worst(found));
        if self.0.len() > self.1 {
            self.0.pop();
        }
    }
}

/// The path of something in the index, or `None` if it isn't there any more
pub fn path_of(db: &Connection, id: i64) -> rusqlite::Result<Option<std::path::PathBuf>> {
    use std::os::unix::ffi::OsStringExt as _;
    let mut parts: Vec<Vec<u8>> = Vec::new();
    let mut find = db.prepare_cached("SELECT parent, name FROM file WHERE id = ?1")?;
    let mut next = id;
    while next != 0 {
        let mut rows = find.query([next])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        next = row.get(0)?;
        parts.push(row.get(1)?);
        if parts.len() > 2 * DEEPEST {
            return Ok(None);
        }
    }
    let mut path = std::path::PathBuf::new();
    for part in parts.into_iter().rev() {
        path.push(std::ffi::OsString::from_vec(part));
    }
    Ok(Some(path))
}

/// The ID of a file or folder
pub fn id_of(db: &Connection, path: &Path) -> rusqlite::Result<Option<i64>> {
    use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
    let mut roots = db.prepare_cached("SELECT id, name FROM file WHERE parent = 0")?;
    let mut rows = roots.query([])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let mut id: i64 = row.get(0)?;
    let root = std::path::PathBuf::from(std::ffi::OsString::from_vec(row.get(1)?));
    let Ok(rest) = path.strip_prefix(&root) else {
        return Ok(None);
    };
    let mut find = db.prepare_cached("SELECT id FROM file WHERE parent = ?1 AND name = ?2")?;
    for part in rest.components() {
        let mut rows = find.query(rusqlite::params![id, part.as_os_str().as_bytes()])?;
        match rows.next()? {
            Some(row) => id = row.get(0)?,
            None => return Ok(None),
        }
    }
    Ok(Some(id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::{Date, Weekday};

    fn query(text: &str) -> Query {
        Query::parse(text, Date::new(2026, 12, 29).unwrap(), Weekday::Monday)
    }

    fn names(all: &[(i64, i64, &str)]) -> Names {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE file(id INTEGER PRIMARY KEY, parent, name BLOB, kind, mtime)",
        )
        .unwrap();
        for (id, parent, name) in all {
            let kind = i64::from(Kind::of_file(name).code());
            db.execute(
                "INSERT INTO file VALUES(?1, ?2, ?3, ?4, 0)",
                rusqlite::params![id, parent, name.as_bytes(), kind],
            )
            .unwrap();
        }
        Names::read(&db).unwrap()
    }

    fn some() -> Names {
        // The folder of 2 comes after it, as after being moved.
        names(&[
            (1, 0, "/home/ana"),
            (2, 7, "Report.pdf"),
            (3, 1, "report.pdf"),
            (4, 1, "Budget Report 2026.txt"),
            (5, 1, "airreports.txt"),
            (6, 1, "京都旅行.txt"),
            (7, 1, "Folder"),
        ])
    }

    fn ids(names: &Names, text: &str, folder: Option<i64>) -> Vec<i64> {
        let mut found = names.find(&query(text), folder, 0, 10);
        found.sort_by(|a, b| b.score.total_cmp(&a.score));
        found.into_iter().map(|f| f.id).collect()
    }

    #[test]
    fn the_best_first() {
        let names = some();
        assert_eq!(ids(&names, "report", None), [3, 2, 4, 5]);
        assert_eq!(ids(&names, "report", Some(7)), [2]);
        assert_eq!(ids(&names, "report", Some(1)).len(), 4);
        assert_eq!(ids(&names, "report -budget 2026", None), [0_i64; 0]);
        assert_eq!(ids(&names, "2026 budget", None), [4]);
        assert_eq!(ids(&names, "京都", None), [6]);
        assert_eq!(ids(&names, "br", None), [4]);
        assert_eq!(ids(&names, "folder OR 京都", None), [7, 6]);
        assert_eq!(ids(&names, "home", None), [0_i64; 0]);
        assert_eq!(names.find(&query("r"), None, 0, 2).len(), 2);
    }

    #[test]
    fn follows_changes() {
        let mut names = some();
        let new = |parent, name: &str| {
            Some(Named {
                parent,
                name: name.into(),
                kind: Kind::Text,
                day: 0,
                depth: 3,
            })
        };
        let change = |id, new| Change { id, new };
        names.apply(vec![
            change(3, None),
            change(8, new(7, "inner")),
            change(9, new(8, "report of today")),
            change(2, new(1, "report moved")),
        ]);
        assert_eq!(ids(&names, "report", Some(7)), [9]);
        let all = ids(&names, "report", None);
        assert!(!all.contains(&3) && all.contains(&2) && all.contains(&9));
        assert!(!names.apply(Vec::new()));
    }

    #[test]
    fn a_million_names() {
        let mut names = Names::default();
        for id in 0..1_000_000_i64 {
            names.entries.push(Entry {
                id,
                parent: if id == 0 { NO_PARENT } else { 0 },
                start: names.text.len() as u32,
                day: 0,
                kind: 2,
                depth: 1,
            });
            names.text += &format!("some file of mine {id}.txt\0");
        }
        let start = std::time::Instant::now();
        assert_eq!(ids(&names, "mine 77777", None).len(), 10);
        // Far more than it takes, for slow computers without optimization
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
    }
}

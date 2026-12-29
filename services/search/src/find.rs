//! Answers a question about files from the index: by names, which are in memory, and by the words in them.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use jiff::civil::Date;
use jiff::tz::TimeZone;
use rusqlite::types::Value;
use rusqlite::{Connection, InterruptHandle, OptionalExtension as _, params, params_from_iter};

use crate::dates::Days;
use crate::extract;
use crate::kinds::{Kind, Reader};
use crate::names::{Change, Names, day_of, id_of, path_of};
use crate::query::{Filter, Query};
use crate::rank::{Facts, of_name};
use crate::rules::Excluded;
use crate::usage::Usage;
use crate::words::{folded, snippet};
use crate::{db, system};

/// The names stay in memory for that long after a question.
const KEPT: Duration = Duration::from_secs(600);
/// How many are looked at more closely
const CANDIDATES: usize = 300;
/// The same if most of them may not fit
const MORE_CANDIDATES: usize = 5000;

/// What the indexer and those who ask have together
pub struct Live {
    folder: PathBuf,
    names: Mutex<Option<Names>>,
    asked: Mutex<Instant>,
    is_complete: AtomicBool,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|e| e.into_inner())
}

impl Live {
    pub fn new(folder: &Path) -> Self {
        Self {
            folder: folder.to_owned(),
            names: Mutex::new(None),
            asked: Mutex::new(Instant::now()),
            is_complete: AtomicBool::new(false),
        }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Whether all folders were looked at once
    pub fn is_complete(&self) -> bool {
        self.is_complete.load(Ordering::Relaxed)
    }

    pub fn set_complete(&self, is_complete: bool) {
        self.is_complete.store(is_complete, Ordering::Relaxed);
    }

    /// What was just written to the index. If the names were read after that, they get it twice, which doesn't matter.
    pub fn apply(&self, changes: Vec<Change>) {
        let mut names = lock(&self.names);
        if names.as_mut().is_some_and(|n| n.apply(changes)) {
            *names = None;
        }
    }

    pub fn forget(&self) {
        *lock(&self.names) = None;
    }

    /// Give the memory back if nobody has asked for a while. Returns whether there is something left to give back.
    pub fn tidy(&self) -> bool {
        if lock(&self.asked).elapsed() >= KEPT {
            self.forget();
        }
        lock(&self.names).is_some()
    }

    fn with<T>(&self, db: &Connection, f: impl FnOnce(&Names) -> T) -> rusqlite::Result<T> {
        *lock(&self.asked) = Instant::now();
        let mut names = lock(&self.names);
        if names.is_none() {
            *names = Some(Names::read(db)?);
        }
        Ok(f(names.as_ref().unwrap_or(&Names::default())))
    }
}

/// A file that was found
#[derive(Debug, Clone, PartialEq)]
pub struct FileHit {
    pub path: PathBuf,
    pub kind: Kind,
    pub snippet: String,
    pub score: f64,
    /// When it was changed, in seconds since 1970
    pub changed: i64,
}

/// What is asked for, besides the words
pub struct Options<'a> {
    pub folder: Option<&'a Path>,
    pub excluded: &'a Excluded,
    pub limit: usize,
    pub has_snippets: bool,
}

/// When a day begins here, in nanoseconds since 1970
fn start_of(day: Date) -> Option<i64> {
    let zoned = day.to_zoned(TimeZone::system()).ok()?;
    i64::try_from(zoned.timestamp().as_nanosecond()).ok()
}

/// The conditions in SQL, with `f` for the file and `a` for the facts about it
fn conditions(filter: &Filter) -> (String, Vec<Value>) {
    let mut all = String::from("1");
    let mut values: Vec<Value> = Vec::new();
    let kinds = |kinds: &[Kind]| {
        let codes: Vec<String> = kinds.iter().map(|k| k.code().to_string()).collect();
        codes.join(",")
    };
    if !filter.kinds.is_empty() {
        all += &format!(" AND f.kind IN ({})", kinds(&filter.kinds));
    }
    if !filter.not_kinds.is_empty() {
        all += &format!(" AND f.kind NOT IN ({})", kinds(&filter.not_kinds));
    }
    let mut add = |text: &str, value: Option<i64>| {
        if let Some(value) = value {
            all += text;
            values.push(value.into());
        }
    };
    if filter.larger.is_some() || filter.smaller.is_some() {
        // Folders have no size that means anything.
        add(" AND f.kind <> ?", Some(Kind::Folder.code().into()));
    }
    add(" AND f.size >= ?", filter.larger);
    add(" AND f.size <= ?", filter.smaller);
    let Days { from, to } = filter.changed.unwrap_or_default();
    add(" AND f.mtime >= ?", from.and_then(start_of));
    add(" AND f.mtime < ?", to.and_then(start_of));
    if let Some(Days { from, to }) = filter.taken {
        let number = |day: Option<Date>| day.map(extract::day_number);
        add(" AND a.taken >= ?", Some(number(from).unwrap_or(i64::MIN)));
        add(" AND a.taken < ?", number(to));
    }
    (all, values)
}

fn is_in(path: &Path, folders: &[String]) -> bool {
    if folders.is_empty() {
        return true;
    }
    let above = path.parent().unwrap_or(path).to_string_lossy();
    let above = format!("{}/", folded(&above));
    folders.iter().all(|f| above.contains(&format!("/{f}/")))
}

/// The best files for a question, or `None` if the folder isn't in the index. `ready` gets a way to stop it from another
/// thread.
pub fn files(
    live: &Live,
    query: &Query,
    options: &Options,
    usage: Option<&Mutex<Usage>>,
    ready: impl FnOnce(InterruptHandle),
) -> rusqlite::Result<Option<Vec<FileHit>>> {
    if query.is_empty() || !query.filter.allows_files() {
        return Ok(Some(Vec::new()));
    }
    let db = db::reader(live.folder())?;
    ready(db.get_interrupt_handle());
    let folder = match options.folder {
        Some(folder) => match id_of(&db, folder)? {
            Some(id) => Some(id),
            None => return Ok(None),
        },
        None => None,
    };
    let is_narrow = !query.filter.is_empty() || folder.is_some();
    let most = if is_narrow {
        MORE_CANDIDATES
    } else {
        CANDIDATES
    };
    let today = crate::usage::today();
    let (filter, values) = conditions(&query.filter);

    // How well each fits by its name, and by its words
    let mut found: HashMap<i64, (Option<f64>, f64)> = HashMap::new();
    if query.all.is_empty() {
        let text = format!(
            "SELECT f.id FROM file f LEFT JOIN fact a ON a.id = f.id WHERE f.parent <> 0 AND {filter}
             ORDER BY f.mtime DESC LIMIT {most}"
        );
        let mut find = db.prepare(&text)?;
        let mut rows = find.query(params_from_iter(&values))?;
        while let Some(row) = rows.next()? {
            found.insert(row.get(0)?, (Some(0.0), 0.0));
        }
    } else {
        let names = live.with(&db, |n| n.find(query, folder, today as u16, most))?;
        found.extend(names.into_iter().map(|n| (n.id, (Some(n.quality), 0.0))));
    }
    if let Some(words) = query.for_words() {
        let text = format!(
            "SELECT words.rowid, bm25(words, 8.0, 4.0, 1.0) FROM words JOIN file f ON f.id = words.rowid
             LEFT JOIN fact a ON a.id = f.id WHERE words MATCH ? AND {filter} ORDER BY 2 LIMIT {most}"
        );
        let mut find = db.prepare(&text)?;
        let all = std::iter::once(Value::from(words)).chain(values.iter().cloned());
        let mut rows = find.query(params_from_iter(all))?;
        while let Some(row) = rows.next()? {
            found.entry(row.get(0)?).or_default().1 = row.get(1)?;
        }
    }

    // What was chosen for these letters before may not be among the best names, if there are many.
    let chosen = usage
        .map(|u| lock(u).picked(&query.whole))
        .unwrap_or_default();
    for uri in chosen {
        let Some(path) = uri.strip_prefix("file://").map(byo_kit::uri::decode) else {
            continue;
        };
        let name = Path::new(&path)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        if of_name(&folded(&name), query).1
            && let Some(id) = id_of(&db, Path::new(&path))?
        {
            found.entry(id).or_insert((None, 0.0));
        }
    }

    let mut hits = judge(
        &db,
        query,
        options,
        &found,
        usage,
        (&filter, &values),
        today,
    )?;
    hits.sort_by(|(_, a), (_, b)| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.path.cmp(&b.path))
    });
    // Some may be gone since a second ago.
    hits.retain({
        let mut left = options.limit;
        move |(_, hit)| {
            let is_there = left > 0 && hit.path.symlink_metadata().is_ok();
            left -= usize::from(is_there);
            is_there
        }
    });
    if options.has_snippets && query.for_words().is_some() {
        let wanted: Vec<String> = query.terms().map(|t| t.plain.clone()).collect();
        for (id, hit) in &mut hits {
            if found.get(id).is_some_and(|f| f.1 < 0.0) {
                hit.snippet = snippet(&text_of(&db, *id, &hit.path).unwrap_or_default(), &wanted);
            }
        }
    }
    Ok(Some(hits.into_iter().map(|(_, hit)| hit).collect()))
}

/// Look at each more closely, and leave out those that don't fit after all.
fn judge(
    db: &Connection,
    query: &Query,
    options: &Options,
    found: &HashMap<i64, (Option<f64>, f64)>,
    usage: Option<&Mutex<Usage>>,
    (filter, values): (&str, &[Value]),
    today: f64,
) -> rusqlite::Result<Vec<(i64, FileHit)>> {
    let text = format!(
        "SELECT f.name, f.kind, f.mtime FROM file f LEFT JOIN fact a ON a.id = f.id WHERE f.id = ? AND {filter}"
    );
    let mut look = db.prepare(&text)?;
    let not = query.for_not();
    let mut has_word = db.prepare("SELECT 1 FROM words WHERE rowid = ?1 AND words MATCH ?2")?;
    let mut hits = Vec::new();
    for (&id, &(quality, words)) in found {
        let all = std::iter::once(Value::from(id)).chain(values.iter().cloned());
        let row = look.query_row(params_from_iter(all), |r| {
            Ok((r.get::<_, Vec<u8>>(0)?, r.get(1)?, r.get::<_, i64>(2)?))
        });
        let Some((name, kind, mtime)) = row.optional()? else {
            continue;
        };
        if let Some(not) = &not
            && has_word.exists(params![id, not])?
        {
            continue;
        }
        let Some(path) = path_of(db, id)? else {
            continue;
        };
        let is_inside = options
            .folder
            .is_none_or(|f| path.starts_with(f) && path != f);
        if !is_inside || !is_in(&path, &query.filter.folders) || options.excluded.has(&path) {
            continue;
        }
        let kind = Kind::from_code(kind);
        let plain = folded(&OsStr::from_bytes(&name).to_string_lossy());
        if query.not.iter().any(|t| plain.contains(&t.plain)) {
            continue;
        }
        let (used, picked) = match usage {
            Some(usage) => lock(usage).of(&uri_of(&path), &query.whole, today),
            None => (0.0, 0.0),
        };
        // From the folder that is asked about, or the one of the person
        let depth = path.components().count().saturating_sub(4);
        let facts = Facts {
            name: quality.unwrap_or_else(|| of_name(&plain, query).0),
            words,
            is_vague: query.is_vague(),
            used,
            picked,
            age: today - f64::from(day_of(mtime)),
            bonus: kind.bonus(),
            depth: u32::try_from(depth).unwrap_or(u32::MAX),
        };
        let hit = FileHit {
            path,
            kind,
            snippet: String::new(),
            score: facts.score(),
            changed: mtime / 1_000_000_000,
        };
        hits.push((id, hit));
    }
    Ok(hits)
}

pub fn uri_of(path: &Path) -> String {
    format!(
        "file://{}",
        byo_kit::uri::encode(path.as_os_str().as_bytes())
    )
}

/// The text of a file, as it was kept, or from the file itself if that is plain text
fn text_of(db: &Connection, id: i64, path: &Path) -> Option<String> {
    let find = "SELECT body FROM text WHERE id = ?1";
    let kept: Option<Vec<u8>> = db.query_row(find, [id], |r| r.get(0)).optional().ok()?;
    if let Some(kept) = kept {
        return Some(db::unpack(&kept));
    }
    let name = path.file_name()?.to_string_lossy();
    if Reader::of_file(&name) != Some(Reader::Plain) || crate::rules::is_secret(&name) {
        return None;
    }
    let mut file = system::open(path).ok()?;
    extract::read(Reader::Plain, &mut file).ok().map(|e| e.text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_by_their_names() {
        let path = Path::new("/home/ana/Documents/Tax 2026/a.pdf");
        let is_in = |f: &str| is_in(path, &[f.to_owned()]);
        assert!(is_in("documents") && is_in("tax 2026") && is_in("documents/tax 2026"));
        assert!(!is_in("doc") && !is_in("a.pdf"));
    }

    #[test]
    fn as_sql() {
        let today = jiff::civil::date(2026, 12, 29);
        let parse = |t| Query::parse(t, today, jiff::civil::Weekday::Monday).filter;
        let (text, values) = conditions(&parse(
            "kind:pdf -kind:folder size:>1kb date:today taken:2025",
        ));
        assert_eq!(text.matches('?').count(), values.len());
        assert!(text.contains("f.kind IN (4)") && text.contains("f.kind NOT IN (1)"));
        assert_eq!(conditions(&Filter::default()).0, "1");
    }
}

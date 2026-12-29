//! Answers a question with all that there is on this computer: the index, or, as long as that isn't finished, the folders
//! themselves and the index of GNOME.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use byo_kit::folders;
use jiff::Zoned;
use jiff::civil::Weekday;
use rusqlite::InterruptHandle;

use crate::content;
use crate::find::{self, FileHit, Live, Options};
use crate::kinds::Kind;
use crate::private::Private;
use crate::query::Query;
use crate::results::Hit;
use crate::rules::Excluded;
use crate::usage::Usage;
use crate::walk;

/// Other indexers that take longer aren't waited for.
const PATIENCE: Duration = Duration::from_millis(1500);

/// What was chosen, as far as it matters for answers
#[derive(Debug, Clone)]
pub struct Rules {
    pub excluded: Excluded,
    pub reads_content: bool,
    /// Sources that aren't searched
    pub off: Vec<String>,
    pub first_day: Weekday,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            excluded: Excluded::default(),
            reads_content: true,
            off: Vec::new(),
            first_day: Weekday::Monday,
        }
    }
}

/// A question about files
#[derive(Debug, Clone, Default)]
pub struct Question {
    pub text: String,
    pub folder: Option<PathBuf>,
    pub limit: usize,
    /// What is there right now, not what was there a while ago
    pub is_fresh: bool,
    pub has_snippets: bool,
}

pub struct Answering {
    pub live: Arc<Live>,
    pub usage: Mutex<Usage>,
    pub private: Mutex<Private>,
    pub rules: Mutex<Rules>,
    /// All files that can be read were read once.
    is_settled: AtomicBool,
    walk: walk::Names,
    home: PathBuf,
}

pub fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|e| e.into_inner())
}

impl Answering {
    pub fn new(live: Arc<Live>, usage: Usage, private: Private, home: PathBuf) -> Self {
        Self {
            live,
            usage: Mutex::new(usage),
            private: Mutex::new(private),
            rules: Mutex::default(),
            is_settled: AtomicBool::new(false),
            walk: walk::Names::default(),
            home,
        }
    }

    pub fn settle(&self) {
        self.is_settled.store(true, Ordering::Relaxed);
    }

    pub fn query(&self, text: &str) -> Query {
        Query::parse(text, Zoned::now().date(), lock(&self.rules).first_day)
    }

    /// Files, the best ones first
    pub fn files(&self, question: &Question, ready: impl FnOnce(InterruptHandle)) -> Vec<FileHit> {
        let query = self.query(&question.text);
        let rules = lock(&self.rules).clone();
        let folder = question.folder.as_deref();
        // Whoever asks about an excluded folder itself gets the names in it, but nothing of what is in the files.
        let is_excluded = folder.is_some_and(|f| rules.excluded.has(f));
        let mut found = None;
        if self.live.is_complete() && !question.is_fresh && !is_excluded {
            let options = Options {
                folder: folder.filter(|f| *f != self.home),
                excluded: &rules.excluded,
                limit: question.limit,
                has_snippets: question.has_snippets,
            };
            found = find::files(&self.live, &query, &options, Some(&self.usage), ready)
                .unwrap_or_else(|e| {
                    // Someone has asked something else meanwhile, and nobody waits for this.
                    let is_stopped =
                        e.sqlite_error_code() == Some(rusqlite::ErrorCode::OperationInterrupted);
                    if !is_stopped {
                        tracing::warn!("can't ask the index: {e}");
                    }
                    is_stopped.then(Vec::new)
                });
        }
        let has_text = self.is_settled.load(Ordering::Relaxed) || !rules.reads_content;
        let is_known = found.is_some();
        let mut hits = match found {
            Some(hits) => hits,
            None => self.by_walking(&query, question, folder.unwrap_or(&self.home)),
        };
        if !is_known && !is_excluded {
            hits.retain(|h| !rules.excluded.has(&h.path));
        }
        // Names are enough for a file manager that wants to know what is there now, but it wanted both before.
        if (!has_text || !is_known && rules.reads_content) && !is_excluded {
            merge(
                &mut hits,
                others(&query, folder, question.limit),
                &rules.excluded,
            );
        }
        hits.truncate(question.limit);
        hits
    }

    fn by_walking(&self, query: &Query, question: &Question, root: &Path) -> Vec<FileHit> {
        if query.whole.is_empty() {
            return Vec::new();
        }
        let found = self
            .walk
            .find(root, &query.whole, question.limit, question.is_fresh);
        let hits = found.into_iter().map(|(rank, path)| {
            let mut hit = hit_of(path);
            hit.score = f64::from(rank);
            hit
        });
        hits.filter(|h| query.filter.has_kind(h.kind)).collect()
    }

    /// What apps have
    pub fn items(&self, query: &Query, limit: usize) -> Vec<Hit> {
        let off = lock(&self.rules).off.clone();
        let usage = lock(&self.usage);
        let found =
            lock(&self.private).find(query, limit, Some(&usage), |s| off.iter().any(|o| o == s));
        found.unwrap_or_else(|e| {
            tracing::warn!("can't search in what apps have: {e}");
            Vec::new()
        })
    }
}

fn hit_of(path: PathBuf) -> FileHit {
    let data = path.symlink_metadata().ok();
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let is_folder = data.as_ref().is_some_and(|d| d.is_dir());
    FileHit {
        kind: if is_folder {
            Kind::Folder
        } else {
            Kind::of_file(&name)
        },
        changed: data.map_or(0, |d| crate::system::changed(&d) / 1_000_000_000),
        path,
        snippet: String::new(),
        score: 0.0,
    }
}

/// What the index of GNOME has, if it is there
fn others(query: &Query, folder: Option<&Path>, limit: usize) -> Vec<content::Match> {
    // It only knows words.
    if query.whole.is_empty() || !query.filter.is_empty() {
        return Vec::new();
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    let Ok(runtime) = runtime else {
        return Vec::new();
    };
    let folder = folder.map(Path::to_owned);
    let find = async {
        tokio::time::timeout(
            PATIENCE,
            content::find(&query.whole, folder.as_ref(), limit),
        )
        .await
    };
    runtime.block_on(find).unwrap_or_default()
}

/// Those with a name that begins like the text come first, then what is in files, then the rest.
fn merge(hits: &mut Vec<FileHit>, others: Vec<content::Match>, excluded: &Excluded) {
    const GOOD: f64 = 60.0;
    let mut at = hits.partition_point(|h| h.score >= GOOD);
    for other in others {
        if excluded.has(&other.path) {
            continue;
        }
        match hits.iter_mut().find(|h| h.path == other.path) {
            Some(hit) if hit.snippet.is_empty() => hit.snippet = other.snippet,
            Some(_) => {}
            None => {
                let mut hit = hit_of(other.path);
                hit.snippet = other.snippet;
                hit.score = GOOD;
                hits.insert(at, hit);
                at += 1;
            }
        }
    }
}

/// A file for those who get everything
pub fn as_hit(file: &FileHit) -> Hit {
    let name = file.path.file_name().unwrap_or_default().to_string_lossy();
    let folder = file.path.parent().unwrap_or(Path::new("/"));
    let home = folders::home();
    let detail = match folder.strip_prefix(&home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => folder.display().to_string(),
    };
    let line = |text: &str| crate::extract::clean(text, 1000).replace('\n', " ");
    let path = file.path.to_str().filter(|p| !p.contains(char::is_control));
    Hit {
        kind: file.kind.name().into(),
        title: line(&name),
        detail: line(&detail),
        snippet: line(&file.snippet),
        path: path.unwrap_or_default().into(),
        // One that can't be written down as it is
        uri: if path.is_none() {
            find::uri_of(&file.path)
        } else {
            String::new()
        },
        date: Some(file.changed),
        score: file.score,
        ..Hit::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_content() {
        let hit = |path: &str, score| FileHit {
            score,
            ..hit_of(path.into())
        };
        let mut hits = vec![
            hit("/a/report.txt", 80.0),
            hit("/a/b/report.txt", 60.0),
            hit("/a/my report", 40.0),
        ];
        let other = |path: &str| content::Match {
            path: path.into(),
            snippet: "a report".into(),
        };
        let excluded = Excluded::parse("/x", Path::new("/"));
        merge(
            &mut hits,
            vec![
                other("/a/other"),
                other("/a/b/report.txt"),
                other("/x/secret"),
            ],
            &excluded,
        );
        let paths: Vec<_> = hits.iter().map(|h| h.path.to_str().unwrap()).collect();
        assert_eq!(
            paths,
            [
                "/a/report.txt",
                "/a/b/report.txt",
                "/a/other",
                "/a/my report"
            ]
        );
        assert_eq!(hits[1].snippet, "a report");
    }

    #[test]
    fn odd_names() {
        let hit = as_hit(&hit_of("/a/b\nc".into()));
        assert_eq!(
            (hit.title.as_str(), hit.path.as_str(), hit.uri.as_str()),
            ("b c", "", "file:///a/b%0Ac")
        );
    }
}

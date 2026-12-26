//! Finds files for everyone, by their names and by what is in them. See `SEARCH.md`.

mod content;
mod names;

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use byo::{Command, Prop};
use byo_kit::folders;
use byo_kit::out::{SharedOut, val};
use byo_kit::props::{get, has, number};
use content::Match;
use names::Names;

/// Indexers that take longer aren't waited for.
const PATIENCE: Duration = Duration::from_millis(1500);

/// The most that one can ask for
const MOST: usize = 500;

struct Request {
    text: String,
    folder: Option<PathBuf>,
    limit: usize,
    is_fresh: bool,
}

impl Request {
    fn parse(props: &[Prop]) -> Self {
        let folder = get(props, "in").map(PathBuf::from);
        Self {
            text: get(props, "text").unwrap_or_default().trim().to_owned(),
            folder: folder.filter(|f| f.is_absolute()),
            limit: (number(props, "limit").unwrap_or(20.0) as usize).clamp(1, MOST),
            is_fresh: has(props, "fresh"),
        }
    }
}

/// Those with a name that begins like the text come first, then what is in files, then the rest.
fn merge(names: Vec<(u32, PathBuf)>, content: Vec<Match>, limit: usize) -> Vec<Match> {
    const GOOD: u32 = 60;
    let split = names.partition_point(|(rank, _)| *rank >= GOOD);
    let by_name = |(_, path): &(u32, PathBuf)| Match {
        path: path.clone(),
        snippet: String::new(),
    };
    let (good, others) = names.split_at(split);
    let all = good.iter().map(by_name);
    let all = all.chain(content).chain(others.iter().map(by_name));
    let mut found: Vec<Match> = Vec::new();
    for one in all {
        match found.iter().position(|m| m.path == one.path) {
            Some(at) if found[at].snippet.is_empty() => found[at].snippet = one.snippet,
            None if found.len() < limit => found.push(one),
            _ => {}
        }
    }
    found
}

/// One path per line, and what is in each on the same line of the other
fn answer(found: &[Match]) -> Vec<Prop> {
    let paths = found.iter().map(|m| m.path.to_string_lossy());
    // One with a line break couldn't be told from two.
    let paths: Vec<_> = paths.map(|p| p.replace('\n', " ")).collect();
    let snippets: Vec<_> = found.iter().map(|m| &*m.snippet).collect();
    let mut props = vec![val("paths", paths.join("\n"))];
    if snippets.iter().any(|s| !s.is_empty()) {
        props.push(val("snippets", snippets.join("\n")));
    }
    props
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("can't start threads");
    let out = SharedOut::new(io::stdout());
    let names = Arc::new(Names::default());
    let reads_content = Arc::new(AtomicBool::new(true));
    // The last request of each program. Whoever types doesn't wait for what they had before.
    let latest: Arc<Mutex<HashMap<String, u64>>> = Arc::default();
    out.batch(|em| {
        em.upsert("search", "files", &[])?;
        let setting = [
            val("domain", "search"),
            val("key", "content"),
            val("default", "true"),
        ];
        em.upsert("setting", "content", &setting)
    });
    byo_kit::input::read(|commands| {
        for command in commands {
            match command {
                Command::Request {
                    kind, seq, props, ..
                } if kind.as_str() == "search" => {
                    let request = Request::parse(&props);
                    let asker = get(&props, "for").unwrap_or_default().to_owned();
                    if let Ok(mut latest) = latest.lock() {
                        latest.insert(asker.clone(), seq);
                    }
                    let (out, names, latest) = (out.clone(), names.clone(), latest.clone());
                    let content = reads_content.load(Ordering::Relaxed);
                    runtime.spawn(async move {
                        let is_old = move || {
                            let latest = latest.lock();
                            latest.is_ok_and(|l| !asker.is_empty() && l.get(&asker) != Some(&seq))
                        };
                        let found = search(request, names, content, is_old).await;
                        out.batch(|em| em.response("search", seq, &answer(&found)));
                    });
                }
                Command::Request { kind, seq, .. } => {
                    let error = [val("error", "unhandled")];
                    out.batch(|em| em.response(kind.as_str(), seq, &error));
                }
                Command::Event {
                    kind, seq, props, ..
                } => {
                    out.batch(|em| em.ack(kind.as_str(), seq, &[]));
                    if kind.as_str() == "change" {
                        let is_on = get(&props, "value") != Some("false");
                        reads_content.store(is_on, Ordering::Relaxed);
                    }
                }
                _ => {}
            }
        }
    });
}

async fn search(
    request: Request,
    names: Arc<Names>,
    reads_content: bool,
    is_old: impl Fn() -> bool + Send + 'static,
) -> Vec<Match> {
    let Request {
        text,
        folder,
        limit,
        is_fresh,
    } = request;
    if text.is_empty() {
        return Vec::new();
    }
    let root = folder.clone().unwrap_or_else(folders::home);
    let query = text.clone();
    let by_name = tokio::task::spawn_blocking(move || match is_old() {
        true => Vec::new(),
        false => names.find(&root, &query, limit, is_fresh),
    });
    let in_files = async {
        match reads_content {
            true => tokio::time::timeout(PATIENCE, content::find(&text, folder.as_ref(), limit))
                .await
                .unwrap_or_default(),
            false => Vec::new(),
        }
    };
    let (by_name, in_files) = tokio::join!(by_name, in_files);
    merge(by_name.unwrap_or_default(), in_files, limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_content() {
        let root = std::env::temp_dir().join("byo-search-test");
        let _ = std::fs::remove_dir_all(&root);
        for file in [
            "a/Report 2026.txt",
            "a/b/report.txt",
            ".x/report",
            "node_modules/report",
            "other",
        ] {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "x").unwrap();
        }
        let found = Names::default().find(&root, "repor", 10, false);
        let paths: Vec<_> = found
            .iter()
            .map(|(_, p)| p.strip_prefix(&root).unwrap())
            .collect();
        assert_eq!(paths.len(), 2, "{paths:?}");
        let inside = vec![
            Match {
                path: root.join("other"),
                snippet: "a report".into(),
            },
            Match {
                path: root.join("a/b/report.txt"),
                snippet: "this report".into(),
            },
        ];
        let all = merge(found, inside, 10);
        assert_eq!(all.len(), 3);
        assert_eq!(all[2].path, root.join("other"));
        let props = answer(&all);
        assert_eq!(get(&props, "paths").unwrap().lines().count(), 3);
        assert_eq!(get(&props, "snippets").unwrap().split('\n').count(), 3);
        std::fs::remove_dir_all(&root).unwrap();
    }
}

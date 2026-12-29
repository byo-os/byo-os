//! Files by their names, where the index doesn't help: as long as it isn't complete, for folders that aren't in it, and for
//! those who need to know what is there right now. Reading all folders takes a second, and then they are in memory for the
//! next letters.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use byo_kit::find;

use crate::rules;

/// How long a list is good enough
const FRESH: Duration = Duration::from_secs(30);

/// Nobody looks for one among more than these.
const MOST: usize = 400_000;

/// All files in a folder, when they were read
#[derive(Default)]
pub struct Names(Mutex<Option<(PathBuf, Instant, Vec<Entry>)>>);

struct Entry {
    path: PathBuf,
    /// How far down it is
    depth: u32,
}

fn walk(root: &Path) -> Vec<Entry> {
    let mut found = Vec::new();
    // One level after the other, so that what is closest is there if there are too many
    let mut level = vec![root.to_owned()];
    let mut depth = 0;
    while !level.is_empty() && depth < 24 {
        let mut next = Vec::new();
        for folder in level {
            for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name.starts_with('.') || name.ends_with('~') {
                    continue;
                }
                let path = entry.path();
                // Links could go in circles.
                if entry.file_type().is_ok_and(|t| t.is_dir())
                    && !rules::is_boring(&name, name == "target")
                {
                    next.push(path.clone());
                }
                found.push(Entry { path, depth });
                if found.len() >= MOST {
                    return found;
                }
            }
        }
        level = next;
        depth += 1;
    }
    found
}

impl Names {
    /// The best ones for a text, with how well they fit. `is_fresh` has everything read again.
    pub fn find(
        &self,
        root: &Path,
        text: &str,
        most: usize,
        is_fresh: bool,
    ) -> Vec<(u32, PathBuf)> {
        let mut known = self.0.lock().expect("nobody panics with it");
        let is_good =
            |(of, at, _): &(PathBuf, Instant, _)| of == root && at.elapsed() < FRESH && !is_fresh;
        if !known.as_ref().is_some_and(is_good) {
            *known = Some((root.to_owned(), Instant::now(), walk(root)));
        }
        let entries = known.iter().flat_map(|(.., entries)| entries);
        let mut found: Vec<(u32, &Entry)> = entries
            .filter_map(|entry| {
                let name = entry.path.file_name()?.to_string_lossy();
                let rank = find::rank(&[&name], text)?;
                // What is further down matters a bit less.
                Some((rank.saturating_sub(2 * entry.depth.min(10)), entry))
            })
            .collect();
        found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.path.cmp(&b.1.path)));
        found.truncate(most);
        let found = found.into_iter();
        found.map(|(rank, e)| (rank, e.path.clone())).collect()
    }
}

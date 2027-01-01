//! Shows backups as folders, see “Sources” in `FILES.md`: `backup:/<place>/<snapshot>/home/ana/…`. All of this can take long, so
//! each request has a thread.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::out::{SharedOut, clean, val};
use byo_kit::props::get;
use byo_kit::tr;
use jiff::tz::TimeZone;

use crate::config::Place;
use crate::engine::{Node, Progress, Stop, Trouble, unstoppable};
use crate::look::{self, Address, Lists, Moment, address};
use crate::password::Password;
use crate::restore::Staging;
use crate::work::{Problem, Tools};

/// Longer lists stay in their file.
const MAX_TEXT: usize = 32 * 1024;

/// More often than that, nobody can see how far it is.
const OFTEN: Duration = Duration::from_millis(250);

/// A place that can be looked into
#[derive(Debug, Clone)]
pub struct Mount {
    pub place: Place,
    pub password: Password,
    /// The device whose snapshots these are
    pub host: String,
    /// Snapshots with their times
    pub snapshots: BTreeMap<String, i64>,
}

#[derive(Default)]
struct State {
    /// There are none while restic is missing.
    tools: Option<Tools>,
    mounts: BTreeMap<String, Mount>,
    jobs: HashMap<u64, Stop>,
}

#[derive(Clone)]
pub struct Source {
    out: SharedOut,
    lists: Lists,
    state: Arc<Mutex<State>>,
}

type Result<T> = std::result::Result<T, Problem>;

fn gone() -> Problem {
    Trouble::Gone.into()
}

/// The word that `byo-files` knows for it
fn error_of(problem: &Problem, name: &str) -> Vec<Prop> {
    let word = match problem {
        Problem::Engine(Trouble::Gone) => "gone",
        Problem::Engine(Trouble::Stopped) => "cancelled",
        Problem::Engine(Trouble::Full) => "full",
        Problem::Away | Problem::Link(_) => "offline",
        Problem::Damaged => "damaged",
        _ => "failed",
    };
    let text = clean(&problem.text(name), 300);
    vec![
        val("error", word),
        val("message", text.trim_end_matches('.').to_owned()),
    ]
}

/// Says how far something is, until it is dropped.
struct Shown<'a> {
    out: &'a SharedOut,
    work: u64,
    said: Option<Instant>,
}

impl Shown<'_> {
    fn show(&mut self, now: Progress) {
        if self.said.is_some_and(|s| s.elapsed() < OFTEN) {
            return;
        }
        self.said = Some(Instant::now());
        let props = [
            val("work", self.work.to_string()),
            val("done", now.done.to_string()),
            val("total", now.total.to_string()),
        ];
        let id = format!("p{}", self.work);
        self.out.batch(|em| em.upsert("file-progress", &id, &props));
    }
}

impl Drop for Shown<'_> {
    fn drop(&mut self) {
        if self.said.is_some() {
            let id = format!("p{}", self.work);
            self.out.batch(|em| em.destroy("file-progress", &id));
        }
    }
}

impl Source {
    pub fn new(out: SharedOut, lists: Lists) -> Self {
        Self {
            out,
            lists,
            state: Arc::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn start(&self) {
        let props = [val("scheme", look::SCHEME), val("can", "read")];
        self.out
            .batch(|em| em.upsert("file-source", "main", &props));
    }

    pub fn set_tools(&self, tools: Option<Tools>) {
        self.lock().tools = tools;
    }

    /// Take over which places there are, and what is in them.
    pub fn set(&self, mounts: Vec<Mount>) {
        let new: BTreeMap<_, _> = mounts
            .into_iter()
            .map(|m| (m.place.id.clone(), m))
            .collect();
        let old = std::mem::replace(&mut self.lock().mounts, new.clone());
        self.out.batch(|em| {
            for (id, mount) in &new {
                let is_same = old.get(id).is_some_and(|o| {
                    o.place.name == mount.place.name && o.snapshots == mount.snapshots
                });
                if is_same {
                    continue;
                }
                let newest = mount.snapshots.values().max().copied().unwrap_or_default();
                let version = format!("{newest}-{}", mount.snapshots.len());
                let props = [
                    val("place", format!("{}:/{id}", look::SCHEME)),
                    val("name", mount.place.name.clone()),
                    val("icon", "inode/directory"),
                    val("note", tr!("Backup")),
                    val("can", "read"),
                    // Those that are there never change.
                    val("changed", format!("{}:/{id}", look::SCHEME)),
                    val("version", version),
                ];
                em.upsert("file-mount", &format!("m-{id}"), &props)?;
            }
            for id in old.keys().filter(|id| !new.contains_key(*id)) {
                em.destroy("file-mount", &format!("m-{id}"))?;
            }
            Ok(())
        });
        for (id, mount) in &new {
            self.lists
                .tidy(id, |snapshot| mount.snapshots.contains_key(snapshot));
        }
        for id in old.keys().filter(|id| !new.contains_key(*id)) {
            self.lists.forget(id);
        }
    }

    fn mount(&self, id: &str) -> Result<(Tools, Mount)> {
        let state = self.lock();
        let mount = state.mounts.get(id).cloned().ok_or_else(gone)?;
        let tools = state
            .tools
            .clone()
            .ok_or(Problem::Engine(Trouble::Missing))?;
        Ok((tools, mount))
    }

    /// The ID of a snapshot, from its ID or its name
    fn find(mount: &Mount, snapshot: &str) -> Option<String> {
        if mount.snapshots.contains_key(snapshot) {
            return Some(snapshot.to_owned());
        }
        let zone = TimeZone::system();
        let mut all = mount.snapshots.iter();
        let found = all.find(|(_, time)| look::name_of(**time, &zone) == snapshot);
        found.map(|(id, _)| id.clone())
    }

    // -- Requests ---------------------------------------------------------------------------

    /// Has to be called at once, so that it can be cancelled.
    pub fn begin(&self, props: &[Prop]) -> u64 {
        let work = get(props, "work").and_then(|w| w.parse().ok()).unwrap_or(0);
        self.lock().jobs.insert(work, unstoppable());
        work
    }

    pub fn cancel(&self, props: &[Prop]) {
        let work = get(props, "work").and_then(|w| w.parse().ok()).unwrap_or(0);
        if let Some(stop) = self.lock().jobs.get(&work) {
            stop.store(true, Ordering::Relaxed);
        }
    }

    pub fn answer(&self, kind: &str, seq: u64, props: &[Prop], work: u64) {
        let stop = self.lock().jobs.get(&work).cloned().unwrap_or_default();
        let text = |name| get(props, name).unwrap_or_default();
        let places: Vec<&str> = text("places").lines().collect();
        let result = match kind {
            "list" => self.list(text("place"), &stop),
            "info" => self.info(&places, &stop),
            "read" => {
                let mut shown = Shown {
                    out: &self.out,
                    work,
                    said: None,
                };
                self.read(&places, Path::new(text("to")), &stop, &mut |now| {
                    shown.show(now)
                })
            }
            _ => Err(Problem::Other),
        };
        self.lock().jobs.remove(&work);
        let props = result.unwrap_or_else(|problem| {
            let first = places.first().copied().unwrap_or(text("place"));
            let id = Address::read(first).map(|a| a.place).unwrap_or_default();
            let name = self.lock().mounts.get(&id).map(|m| m.place.name.clone());
            error_of(&problem, &name.unwrap_or(id))
        });
        self.out.batch(|em| em.response(kind, seq, &props));
    }

    fn list(&self, place: &str, stop: &Stop) -> Result<Vec<Prop>> {
        let at = Address::read(place).ok_or_else(gone)?;
        let folder = |time: i64, name: &str| {
            let name = byo_kit::uri::encode(name.as_bytes());
            format!("d - {time} {name}\n")
        };
        if at.place.is_empty() {
            let state = self.lock();
            let all = state.mounts.keys().map(|id| folder(0, id));
            return Ok(vec![val("entries", all.collect::<String>())]);
        }
        let (tools, mount) = self.mount(&at.place)?;
        if at.snapshot.is_empty() {
            let zone = TimeZone::system();
            let mut times: Vec<i64> = mount.snapshots.values().copied().collect();
            times.sort_unstable();
            let all = times.iter().map(|t| folder(*t, &look::name_of(*t, &zone)));
            return Ok(vec![val("entries", all.collect::<String>())]);
        }
        let snapshot = Self::find(&mount, &at.snapshot).ok_or_else(gone)?;
        let path = self.lists.path(&at.place, &snapshot, &at.path);
        if !path.exists() {
            let both = (&mount.place, &mount.password);
            let nodes = tools.list(both, &snapshot, &at.path, stop)?;
            self.lists.save(&path, &nodes)?;
        }
        let long = fs::metadata(&path)?.len() > MAX_TEXT as u64;
        Ok(vec![match (long, path.to_str()) {
            (true, Some(path)) => val("path", path.to_owned()),
            _ => val("entries", fs::read_to_string(&path)?),
        }])
    }

    /// Only for single files, as nobody knows how much is in a folder without looking through all of it
    fn info(&self, places: &[&str], stop: &Stop) -> Result<Vec<Prop>> {
        let mut size = 0;
        for place in places {
            let node = self.node(place, stop)?;
            match node.kind {
                crate::engine::NodeKind::Folder => return Ok(Vec::new()),
                _ => size += node.size,
            }
        }
        Ok(vec![
            val("size", size.to_string()),
            val("files", places.len().to_string()),
        ])
    }

    fn node(&self, place: &str, stop: &Stop) -> Result<Node> {
        let at = Address::read(place).ok_or_else(gone)?;
        let (above, name) = at.split().ok_or_else(gone)?;
        let (tools, mount) = self.mount(&at.place)?;
        let snapshot = Self::find(&mount, &at.snapshot).ok_or_else(gone)?;
        let nodes = tools.list((&mount.place, &mount.password), &snapshot, above, stop)?;
        nodes
            .into_iter()
            .find(|n| n.name() == name)
            .ok_or_else(gone)
    }

    fn read(
        &self,
        places: &[&str],
        to: &Path,
        stop: &Stop,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<Vec<Prop>> {
        if !to.is_absolute() || places.is_empty() {
            return Err(gone());
        }
        let mut made: Vec<PathBuf> = Vec::new();
        let result = (|| -> Result<u64> {
            let mut problems = 0;
            for place in places {
                let at = Address::read(place).ok_or_else(gone)?;
                let (_, name) = at.split().ok_or_else(gone)?;
                let to = to.join(name);
                let staging = Staging::new(to.parent().ok_or_else(gone)?)?;
                problems += self.fetch(&at, staging.path(), stop, progress)?;
                byo_kit::files::rename(&staging.path().join(name), &to)?;
                made.push(to);
            }
            Ok(problems)
        })();
        if result.is_err() {
            for path in made {
                let removed = fs::remove_dir_all(&path);
                let _ = removed.or_else(|_| fs::remove_file(&path));
            }
        }
        let problems = result?;
        Ok(match problems {
            0 => Vec::new(),
            count => vec![val("left-out", count.to_string())],
        })
    }

    /// Restore one thing into an empty folder. Returns how much of it couldn't be restored.
    pub fn fetch(
        &self,
        at: &Address,
        to: &Path,
        stop: &Stop,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<u64> {
        let whole = at.path.trim_end_matches('/');
        let whole = if whole.is_empty() { "/" } else { whole };
        let (above, name) = at.split().unwrap_or((whole, ""));
        let (tools, mount) = self.mount(&at.place)?;
        let snapshot = Self::find(&mount, &at.snapshot).ok_or_else(gone)?;
        let both = (&mount.place, &mount.password);
        let restored = tools.restore(both, (&snapshot, above, name), to, stop, progress)?;
        let is_there = name.is_empty() || fs::symlink_metadata(to.join(name)).is_ok();
        match is_there {
            true => Ok(restored.problems),
            false => Err(gone()),
        }
    }

    // -- For our own app --------------------------------------------------------------------

    /// When a folder or file was different. `is_folder` is about what is in it.
    pub fn moments(
        &self,
        place: &str,
        path: &str,
        is_folder: bool,
        stop: &Stop,
    ) -> Result<Vec<Moment>> {
        let (tools, mount) = self.mount(place)?;
        let mut pattern = crate::engine::escape(path.trim_end_matches('/'));
        if is_folder {
            pattern.push_str("/*");
        }
        let both = (&mount.place, &mount.password);
        let found = tools.search(both, &mount.host, &pattern, stop)?;
        if is_folder {
            // All of these lists are here now, so going back in time is fast.
            for (snapshot, nodes) in &found {
                let list = self.lists.path(place, snapshot, path);
                let is_inside = |n: &Node| n.path.rsplit_once('/').is_some_and(|(a, _)| a == path);
                let nodes: Vec<Node> = nodes.iter().filter(|n| is_inside(n)).cloned().collect();
                if mount.snapshots.contains_key(snapshot) && !list.exists() && !nodes.is_empty() {
                    self.lists.save(&list, &nodes)?;
                }
            }
        }
        Ok(look::moments(&found, &mount.snapshots))
    }

    /// The place of something at a moment
    pub fn address(&self, place: &str, time: i64, path: &str) -> String {
        address(place, &look::name_of(time, &TimeZone::system()), path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    #[test]
    fn lists() {
        let folder = Folder::new("source");
        let (out, take) = byo_kit::out::test_out();
        let source = Source::new(out, Lists::new(folder.path().to_owned()));
        source.start();
        let id = "a".repeat(64);
        let mount = Mount {
            place: Place {
                id: "disk".into(),
                name: "My Disk".into(),
                ..Place::default()
            },
            password: Password::new().unwrap(),
            host: "dev1".into(),
            snapshots: [(id.clone(), 1_800_000_000)].into(),
        };
        source.set(vec![mount.clone()]);
        let text = take();
        assert!(
            text.contains("scheme=backup") && text.contains("name=\"My Disk\""),
            "{text}"
        );
        // The same once more says nothing.
        source.set(vec![mount]);
        assert!(!take().contains("file-mount"));
        let ask = |kind: &str, props: &[Prop]| {
            let work = source.begin(props);
            source.answer(kind, 7, props, work);
            take()
        };
        assert!(ask("list", &[val("place", "backup:/")]).contains("d - 0 disk"));
        // Nothing works without restic.
        let text = ask("list", &[val("place", "backup:/disk/x/home")]);
        assert!(text.contains(".list 7 error="), "{text}");
        assert!(ask("list", &[val("place", "backup:/other")]).contains("error=gone"));
        assert!(
            ask("read", &[val("places", "backup:/disk"), val("to", "/tmp")]).contains("error=gone")
        );
        assert!(ask("write", &[]).contains("error="));
        source.set(Vec::new());
        assert!(take().contains("-file-mount m-disk"));
    }
}

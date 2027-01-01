//! What `byo-files` asks for, see "Sources" in `FILES.md`.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use byo::Prop;
use byo::memory::{self, Stash};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::props::{get, has};
use byo_kit::tr;
use byo_kit::uri;

use crate::create;
use crate::edit::{self, Edit};
use crate::extract::Item;
use crate::formats::Stop;
use crate::job::Job;
use crate::names::parts_of;
use crate::store::{Archive, Found, Store, lock};
use crate::tree::{Kind, ROOT};
use crate::trouble::{Result, Trouble};

/// The types of files that can be looked into
pub const MOUNTS: [&str; 16] = [
    "application/zip",
    "application/x-7z-compressed",
    "application/vnd.rar",
    "application/x-rar",
    "application/vnd.ms-cab-compressed",
    "application/x-tar",
    "application/x-compressed-tar",
    "application/x-bzip2-compressed-tar",
    "application/x-bzip-compressed-tar",
    "application/x-xz-compressed-tar",
    "application/x-zstd-compressed-tar",
    "application/gzip",
    "application/x-bzip2",
    "application/x-bzip",
    "application/x-xz",
    "application/zstd",
];

/// Longer lists are in shared memory.
const MAX_TEXT: usize = 32 * 1024;

/// How many lists others may still read
const KEPT: usize = 32;

pub struct Service {
    pub store: Store,
    out: SharedOut,
    /// What is being done, by the numbers that whoever asked has given to it
    jobs: Mutex<HashMap<u64, Stop>>,
    /// Only one thing changes archives at a time.
    editing: Mutex<()>,
    shown: Mutex<Vec<String>>,
    /// The archives that are shown, by their places: ID, properties, and the files on the disk
    mounts: Mutex<Mounts>,
    lists: Mutex<VecDeque<File>>,
    watch: Sender<Watch>,
}

pub enum Watch {
    /// The folders that have archives in them that are shown
    Folders(Vec<PathBuf>),
    /// Something in them is different.
    Changed,
}

#[derive(Default)]
struct Mounts {
    next: u64,
    all: BTreeMap<PathBuf, (String, Vec<Prop>)>,
}

/// Says how many things couldn't be copied, if there are any
fn left_out_prop(count: u64) -> Vec<Prop> {
    let prop = (count > 0).then(|| val("left-out", count.to_string()));
    prop.into_iter().collect()
}

impl Service {
    pub fn new(store: Store, out: SharedOut, watch: Sender<Watch>) -> Self {
        Self {
            store,
            out,
            jobs: Mutex::default(),
            editing: Mutex::default(),
            shown: Mutex::default(),
            mounts: Mutex::default(),
            lists: Mutex::default(),
            watch,
        }
    }

    pub fn start(&self) {
        let props = [
            val("scheme", "archive"),
            val("mounts", MOUNTS.join(",")),
            val("makes", [create::ZIP, create::TAR].join(",")),
            val("can", "read write make move remove"),
            flag("nested"),
        ];
        self.out
            .batch(|em| em.upsert("file-source", "main", &props));
    }

    /// A job for a request. Has to be made at once, so that it can be cancelled.
    pub fn job(&self, props: &[Prop]) -> Job {
        let work = work_of(props);
        let stop = Stop::default();
        lock(&self.jobs).insert(work, stop.clone());
        Job::new(self.out.clone(), work, stop, has(props, "sure"))
    }

    pub fn cancel(&self, props: &[Prop]) {
        if let Some(stop) = lock(&self.jobs).get(&work_of(props)) {
            stop.store(true, Ordering::Relaxed);
        }
    }

    /// Do what is asked for, and say how it went.
    pub fn answer(&self, kind: &str, seq: u64, props: &[Prop], mut job: Job) {
        // A mistake in the code for one of the formats shouldn't end everything else.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.run(kind, props, &mut job)
        }));
        let result = result.unwrap_or_else(|_| Err(Trouble::damaged()));
        let result = match job.is_stopped() && result.is_err() {
            true => Err(Trouble::new("cancelled")),
            false => result,
        };
        lock(&self.jobs).remove(&work_of(props));
        drop(job);
        let props = result.unwrap_or_else(|trouble| {
            tracing::info!("{kind}: {trouble:?}");
            let mut props = vec![val("error", trouble.word)];
            if trouble.word == "login" {
                props.push(val("asks", "password"));
            }
            props.extend(trouble.message.map(|m| val("message", m)));
            props
        });
        self.out.batch(|em| em.response(kind, seq, &props));
    }

    fn run(&self, kind: &str, props: &[Prop], job: &mut Job) -> Result<Vec<Prop>> {
        let text = |name| get(props, name).unwrap_or_default();
        let to = Path::new(text("to"));
        match kind {
            "list" => self.list(text("place"), job),
            "info" => self.info(&lines(props, "places"), job),
            "read" => self.read(&lines(props, "places"), to, job),
            "write" => {
                let paths = lines(props, "paths").into_iter().map(PathBuf::from);
                let pairs = with_names(paths.collect(), props)?;
                let (path, folder) = self.folder(text("to"), job)?;
                let place = |(from, name)| (from, join(&folder, name));
                let files = pairs.into_iter().map(place).collect();
                self.edit(&path, &Edit::Write(files), job)
            }
            "make" => {
                let place = Path::new(text("place"));
                let name = place.file_name().unwrap_or_default().to_string_lossy();
                let name = good_name(&name)?;
                let above = place.parent().unwrap_or(place).to_string_lossy();
                let (path, folder) = self.folder(&above, job)?;
                self.edit(&path, &Edit::Make(join(&folder, name)), job)
            }
            "move" => {
                let pairs = with_names(lines(props, "places"), props)?;
                let (path, folder) = self.folder(text("to"), job)?;
                let mut moves = Vec::new();
                for (place, name) in pairs {
                    let from = self.inside(&place, &path, job)?;
                    moves.push((from, join(&folder, name)));
                }
                self.edit(&path, &Edit::Move(moves), job)
            }
            "remove" => {
                let places = lines(props, "places");
                let first = places.first().ok_or_else(|| Trouble::new("gone"))?;
                let path = self.store.find(first, false, job)?.archive.path.clone();
                let all = places.iter().map(|place| self.inside(place, &path, job));
                let all = all.collect::<Result<_>>()?;
                self.edit(&path, &Edit::Remove(all), job)
            }
            "create" => {
                let paths: Vec<_> = lines(props, "paths")
                    .into_iter()
                    .map(PathBuf::from)
                    .collect();
                if !to.is_absolute() || paths.iter().any(|p| !p.is_absolute()) {
                    return Err(Trouble::new("gone"));
                }
                create::create(&paths, to, text("type"), job)?;
                Ok(Vec::new())
            }
            "login" => {
                self.store.log_in(text("place"), text("password"), job)?;
                self.show_mounts();
                Ok(Vec::new())
            }
            _ => Err(Trouble::new("unhandled")),
        }
    }

    // -- Looking ------------------------------------------------------------------

    fn list(&self, place: &str, job: &mut Job) -> Result<Vec<Prop>> {
        let found = self.store.find(place, true, job)?;
        if !found.is_folder() {
            return Err(Trouble::unsupported(tr!(
                "This item is only a link to another item"
            )));
        }
        let tree = &found.archive.tree;
        let text = |number: Option<u64>| number.map_or("-".to_owned(), |n| n.to_string());
        let mut entries = String::new();
        for child in &found.node().children {
            let node = &tree.nodes[*child];
            let what = match node.kind {
                Kind::Folder => 'd',
                Kind::File(_) => 'f',
                Kind::Link(_) => 'l',
            };
            let (size, time) = (text(node.size), text(node.time));
            let name = uri::encode(node.name.as_bytes());
            entries.push_str(&format!("{what} {size} {time} {name}\n"));
        }
        if entries.len() <= MAX_TEXT {
            return Ok(vec![val("entries", entries)]);
        }
        let mut stash = Stash::new()?;
        stash.write_all(entries.as_bytes())?;
        let file = stash.into_file()?;
        let path = memory::path_of(&file);
        let mut lists = lock(&self.lists);
        // It is only there for as long as we have it open.
        lists.push_back(file);
        if lists.len() > KEPT {
            lists.pop_front();
        }
        Ok(vec![val("path", path)])
    }

    fn info(&self, places: &[String], job: &mut Job) -> Result<Vec<Prop>> {
        let (mut size, mut files) = (0u64, 0u64);
        for place in places {
            let found = self.store.find(place, false, job)?;
            for node in found.archive.tree.all_in(found.node) {
                size = size.saturating_add(node.size.unwrap_or(0));
                files += u64::from(node.kind != Kind::Folder);
            }
        }
        Ok(vec![
            val("size", size.to_string()),
            val("files", files.to_string()),
        ])
    }

    fn read(&self, places: &[String], to: &Path, job: &mut Job) -> Result<Vec<Prop>> {
        if !to.is_absolute() {
            return Err(Trouble::new("gone"));
        }
        // All that is wanted from one archive is read at once, as it can only be read from its
        // start.
        let mut all: Vec<(Arc<Archive>, Vec<Item>)> = Vec::new();
        for place in places {
            let found = self.store.find(place, false, job)?;
            let item = Item {
                node: found.node,
                name: found.name().to_owned(),
            };
            match all.iter_mut().find(|(a, _)| Arc::ptr_eq(a, &found.archive)) {
                Some((_, items)) => items.push(item),
                None => all.push((found.archive, vec![item])),
            }
        }
        let mut left_out = 0;
        for (i, (archive, items)) in all.iter().enumerate() {
            match self.store.extract(archive, items, to, job) {
                Ok(count) => left_out += count,
                Err(e) => {
                    // It can be asked for again after a question, so nothing may be there.
                    for item in all[..i].iter().flat_map(|(_, items)| items) {
                        let path = to.join(&item.name);
                        let removed = std::fs::remove_dir_all(&path);
                        let _ = removed.or_else(|_| std::fs::remove_file(&path));
                    }
                    return Err(e);
                }
            }
        }
        Ok(left_out_prop(left_out))
    }

    // -- Changing -----------------------------------------------------------------

    /// The archive that something is put into, and the folder in it
    fn folder(&self, place: &str, job: &mut Job) -> Result<(PathBuf, Vec<String>)> {
        let found = self.store.find(place, true, job)?;
        must_change(&found)?;
        match found.is_folder() {
            true => Ok((found.archive.path.clone(), found.parts)),
            false => Err(Trouble::new("gone")),
        }
    }

    /// Where something is in the archive that is going to change
    fn inside(&self, place: &str, archive: &Path, job: &mut Job) -> Result<Vec<String>> {
        let found = self.store.find(place, false, job)?;
        must_change(&found)?;
        match found.archive.path == archive && found.node != ROOT {
            true => Ok(found.parts),
            false => Err(Trouble::new("unsupported")),
        }
    }

    fn edit(&self, path: &Path, edit: &Edit, job: &mut Job) -> Result<Vec<Prop>> {
        let left_out = {
            let _editing = lock(&self.editing);
            edit::edit(path, edit, job)?
        };
        self.show_mounts();
        Ok(left_out_prop(left_out))
    }

    // -- What is shown ------------------------------------------------------------

    /// `show_mounts` has to follow, which can take long.
    pub fn show(&self, props: &[Prop]) {
        *lock(&self.shown) = lines(props, "places");
    }

    /// Say what there is to know about the archives that are shown, if it is something new.
    pub fn show_mounts(&self) {
        // Held for all of it, so that two of us don't mix up what was before.
        let mut mounts = lock(&self.mounts);
        let shown = lock(&self.shown).clone();
        let mut all: BTreeMap<PathBuf, Vec<Prop>> = BTreeMap::new();
        let mut folders = Vec::new();
        for place in &shown {
            // Why it can't be shown is said when it is listed.
            let archives = self.store.around(place, &mut Job::quiet());
            for archive in archives.unwrap_or_default() {
                folders.extend(archive.outer.0.parent().map(Path::to_owned));
                all.insert(archive.place.clone(), mount_props(&archive));
            }
        }
        folders.sort();
        folders.dedup();
        let _ = self.watch.send(Watch::Folders(folders));
        let mounts = &mut *mounts;
        self.out.batch(|em| {
            for (id, _) in mounts
                .all
                .iter()
                .filter(|(p, _)| !all.contains_key(*p))
                .map(|m| m.1)
            {
                em.destroy("file-mount", id)?;
            }
            for (place, props) in &all {
                let (id, before) = mounts.all.get(place).cloned().unwrap_or_else(|| {
                    mounts.next += 1;
                    (format!("m{}", mounts.next), Vec::new())
                });
                if before != *props {
                    em.upsert("file-mount", &id, props)?;
                }
                mounts.all.insert(place.clone(), (id, props.clone()));
            }
            Ok(())
        });
        mounts.all.retain(|place, _| all.contains_key(place));
    }
}

fn mount_props(archive: &Archive) -> Vec<Prop> {
    let place = archive.place.to_string_lossy();
    let name = &*archive.name;
    let icon = byo_kit::types::by_name(name).unwrap_or(create::ZIP);
    let note = match archive.is_locked {
        true => format!("{}, password-protected", archive.format.name()),
        false => archive.format.name(),
    };
    let can = match archive.can_change {
        true => "read write make move remove",
        false => "read",
    };
    let mut props = vec![
        val("place", place),
        val("name", name),
        val("icon", icon),
        val("note", note),
        val("size", archive.size().to_string()),
        val("can", can),
        val("version", archive.outer.1.text()),
    ];
    if archive.is_quick() {
        props.push(flag("quick"));
    }
    props
}

fn must_change(found: &Found) -> Result {
    if found.archive.can_change {
        return Ok(());
    }
    let name = &found.archive.name;
    let text = tr!("“{name}” can’t be modified", name);
    Err(Trouble::with("read-only", text))
}

fn work_of(props: &[Prop]) -> u64 {
    get(props, "work").and_then(|w| w.parse().ok()).unwrap_or(0)
}

fn lines(props: &[Prop], name: &str) -> Vec<String> {
    let text = get(props, name).unwrap_or_default();
    text.lines().map(str::to_owned).collect()
}

/// Each with the name that it gets
fn with_names<T>(all: Vec<T>, props: &[Prop]) -> Result<Vec<(T, String)>> {
    let names = lines(props, "names");
    if all.is_empty() || all.len() != names.len() {
        return Err(Trouble::new("failed"));
    }
    let pair = |(one, name): (T, String)| Ok((one, good_name(&name)?));
    all.into_iter().zip(names).map(pair).collect()
}

/// A name that others can have on their disks as well
fn good_name(name: &str) -> Result<String> {
    match parts_of(name, true).as_deref() {
        Some([one]) if one == name => Ok(name.to_owned()),
        _ => Err(Trouble::unsupported(tr!(
            "This name can’t be used in an archive"
        ))),
    }
}

fn join(folder: &[String], name: String) -> Vec<String> {
    folder.iter().cloned().chain([name]).collect()
}

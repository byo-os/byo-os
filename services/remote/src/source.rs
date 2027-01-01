//! What `byo-files` asks for, see "Sources" in `FILES.md`. All of this can take long, so each request has a thread.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use byo::Prop;
use byo::memory::{self, Stash};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::props::get;
use byo_kit::tr;
use byo_kit::uri;

use crate::place::{self, is_name};
use crate::sftp::{Facts, Kind, Result, Sftp, Trouble};

/// Longer lists are in shared memory.
const MAX_TEXT: usize = 32 * 1024;
/// How many lists others may still read
const KEPT: usize = 32;
/// Folders can't be deeper than that. There could be no end otherwise.
const DEEPEST: usize = 128;
/// More often than that, nobody can see how far it is.
const OFTEN: Duration = Duration::from_millis(250);
/// With answers that take no longer, there are thumbnails.
const QUICK: u32 = 50;

/// What kind of source it is
#[derive(Debug, Clone)]
pub struct Look {
    pub scheme: &'static str,
    /// The type of the icons of its computers, and what is said about them
    pub icon: String,
    pub note: &'static str,
    /// Folders are removed there with all that is in them, such as to a trash.
    pub removes_folders: bool,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            scheme: place::SCHEME,
            icon: byo_kit::types::folder_for("remote"),
            note: tr!("Remote computer"),
            removes_folders: false,
        }
    }
}

/// The files of one computer
struct Mount {
    name: String,
    home: String,
    /// `None` while the connection is lost
    sftp: Option<Arc<Sftp>>,
    is_quick: bool,
    version: u64,
    changed: Vec<String>,
    /// If less is possible than elsewhere
    can: Option<String>,
}

pub struct Source {
    out: SharedOut,
    look: Look,
    mounts: Mutex<BTreeMap<String, Mount>>,
    jobs: Mutex<HashMap<u64, Arc<AtomicBool>>>,
    /// The folders that are shown, and when they were changed
    shown: Mutex<BTreeMap<String, Option<Facts>>>,
    lists: Mutex<VecDeque<File>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().expect("nobody panics with it")
}

/// Something that is being done
pub struct Job {
    out: SharedOut,
    work: u64,
    stop: Arc<AtomicBool>,
    done: u64,
    total: Option<u64>,
    said: Option<Instant>,
}

impl Job {
    /// More bytes are there. Returns whether to go on.
    fn go_on(&mut self, bytes: u64) -> bool {
        self.done += bytes;
        if self.said.is_none_or(|said| said.elapsed() > OFTEN) {
            self.said = Some(Instant::now());
            let mut props = vec![
                val("work", self.work.to_string()),
                val("done", self.done.to_string()),
            ];
            let total = self.total.filter(|t| *t >= self.done);
            props.extend(total.map(|t| val("total", t.to_string())));
            let id = format!("p{}", self.work);
            self.out.batch(|em| em.upsert("file-progress", &id, &props));
        }
        !self.stop.load(Ordering::Relaxed)
    }

    fn check(&self) -> Result {
        match self.stop.load(Ordering::Relaxed) {
            true => Err(Trouble::Cancelled),
            false => Ok(()),
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if self.said.is_some() {
            let id = format!("p{}", self.work);
            self.out.batch(|em| em.destroy("file-progress", &id));
        }
    }
}

fn lines(props: &[Prop], name: &str) -> Vec<String> {
    let text = get(props, name).unwrap_or_default();
    text.lines().map(str::to_owned).collect()
}

/// Each with the name that it gets
fn with_names(props: &[Prop], name: &str) -> Result<Vec<(String, String)>> {
    let (all, names) = (lines(props, name), lines(props, "names"));
    if all.is_empty() || all.len() != names.len() || !names.iter().all(|n| is_name(n)) {
        return Err(Trouble::Unsupported);
    }
    Ok(all.into_iter().zip(names).collect())
}

fn error_of(trouble: &Trouble, name: &str) -> Vec<Prop> {
    let (word, message) = match trouble {
        Trouble::Gone => ("gone", None),
        Trouble::Denied => ("denied", None),
        Trouble::Exists => ("exists", None),
        Trouble::Unsupported => ("unsupported", None),
        Trouble::Cancelled => ("cancelled", None),
        Trouble::Offline => ("offline", Some(tr!("Not connected to “{name}”", name))),
        Trouble::Failed(text) => ("failed", Some(byo_kit::out::clean(text, 200))),
        Trouble::Local(io::ErrorKind::StorageFull) => ("full", None),
        Trouble::Local(io::ErrorKind::PermissionDenied) => ("denied", None),
        Trouble::Local(io::ErrorKind::NotFound) => ("gone", None),
        Trouble::Local(io::ErrorKind::AlreadyExists) => ("exists", None),
        Trouble::Local(_) => ("failed", None),
    };
    let mut props = vec![val("error", word)];
    props.extend(message.map(|m| val("message", m)));
    props
}

impl Source {
    pub fn new(out: SharedOut) -> Self {
        Self::with(out, Look::default())
    }

    pub fn with(out: SharedOut, look: Look) -> Self {
        Self {
            out,
            look,
            mounts: Mutex::default(),
            jobs: Mutex::default(),
            shown: Mutex::default(),
            lists: Mutex::default(),
        }
    }

    pub fn start(&self) {
        let props = [
            val("scheme", self.look.scheme),
            val("can", "read write make move remove"),
        ];
        self.out
            .batch(|em| em.upsert("file-source", "main", &props));
    }

    fn split<'a>(&self, place: &'a str) -> Option<(&'a str, &'a str)> {
        place::split_scheme(self.look.scheme, place)
    }

    // -- Computers ----------------------------------------------------------------------

    /// There is a connection. The files are listed again if there was one before.
    pub fn connect(&self, id: &str, name: &str, home: &str, sftp: Arc<Sftp>, latency: Option<u32>) {
        let mut mounts = lock(&self.mounts);
        let before = mounts.get(id);
        let version = before.map_or(0, |m| m.version) + 1;
        let can = before.and_then(|m| m.can.clone());
        let mount = Mount {
            name: name.to_owned(),
            home: home.to_owned(),
            sftp: Some(sftp),
            is_quick: latency.is_some_and(|l| l <= QUICK),
            version,
            changed: Vec::new(),
            can,
        };
        self.show(id, &mount);
        mounts.insert(id.to_owned(), mount);
    }

    pub fn set_latency(&self, id: &str, latency: u32) {
        let mut mounts = lock(&self.mounts);
        // Only once, as pictures would come and go otherwise
        if let Some(mount) = mounts.get_mut(id)
            && !mount.is_quick
            && latency <= QUICK
        {
            mount.is_quick = true;
            self.show(id, mount);
        }
    }

    /// What of `read write make move remove` is possible there
    pub fn set_can(&self, id: &str, can: &str) {
        let mut mounts = lock(&self.mounts);
        if let Some(mount) = mounts.get_mut(id)
            && mount.can.as_deref() != Some(can)
        {
            mount.can = Some(can.to_owned());
            self.show(id, mount);
        }
    }

    /// The other side says that something is different in these folders, or anywhere if there are none.
    pub fn changed(&self, id: &str, paths: &[String]) {
        let mut mounts = lock(&self.mounts);
        if let Some(mount) = mounts.get_mut(id) {
            let place = |path: &String| place::of_scheme(self.look.scheme, id, path);
            mount.version += 1;
            mount.changed = paths.iter().map(place).collect();
            self.show(id, mount);
        }
    }

    /// The connection is lost, but what is shown may stay.
    pub fn lose(&self, id: &str) {
        if let Some(mount) = lock(&self.mounts).get_mut(id) {
            mount.sftp = None;
        }
    }

    /// Nobody wants the connection any more.
    pub fn disconnect(&self, id: &str) {
        if lock(&self.mounts).remove(id).is_some() {
            self.out.batch(|em| {
                em.destroy("file-mount", &format!("home-{id}"))?;
                em.destroy("file-mount", &format!("all-{id}"))
            });
        }
    }

    fn show(&self, id: &str, mount: &Mount) {
        let props = |path: &str, name: &str| {
            let mut props = vec![
                val("place", place::of_scheme(self.look.scheme, id, path)),
                val("name", name),
                val("icon", self.look.icon.clone()),
                val("note", self.look.note),
                val("version", mount.version.to_string()),
            ];
            if !mount.changed.is_empty() {
                props.push(val("changed", mount.changed.join("\n")));
            }
            props.extend(mount.is_quick.then(|| flag("quick")));
            props.extend(mount.can.clone().map(|can| val("can", can)));
            props
        };
        let mut home = props(&mount.home, &mount.name);
        home.push(flag("sidebar"));
        let all = props("/", &mount.name);
        self.out.batch(|em| {
            if mount.home != "/" {
                em.upsert("file-mount", &format!("all-{id}"), &all)?;
            }
            em.upsert("file-mount", &format!("home-{id}"), &home)
        });
    }

    /// The connection for a place, and the path there
    fn find(&self, place: &str) -> Result<(Arc<Sftp>, String)> {
        let (id, path) = self.split(place).ok_or(Trouble::Gone)?;
        let path = place::clean(path).ok_or(Trouble::Gone)?;
        let sftp = lock(&self.mounts).get(id).and_then(|m| m.sftp.clone());
        Ok((sftp.ok_or(Trouble::Offline)?, path))
    }

    // -- Requests -----------------------------------------------------------------------

    /// Has to be made at once, so that it can be cancelled.
    pub fn job(&self, props: &[Prop]) -> Job {
        let work = get(props, "work").and_then(|w| w.parse().ok()).unwrap_or(0);
        let stop = Arc::new(AtomicBool::new(false));
        lock(&self.jobs).insert(work, stop.clone());
        Job {
            out: self.out.clone(),
            work,
            stop,
            done: 0,
            total: None,
            said: None,
        }
    }

    pub fn cancel(&self, props: &[Prop]) {
        let work = get(props, "work").and_then(|w| w.parse().ok()).unwrap_or(0);
        if let Some(stop) = lock(&self.jobs).get(&work) {
            stop.store(true, Ordering::Relaxed);
        }
    }

    pub fn answer(&self, kind: &str, seq: u64, props: &[Prop], mut job: Job) {
        let work = job.work;
        let result = self.run(kind, props, &mut job);
        lock(&self.jobs).remove(&work);
        drop(job);
        let props = result.unwrap_or_else(|trouble| {
            let place = ["place", "to", "places"].iter().find_map(|n| get(props, n));
            let id = place
                .and_then(|p| self.split(p.lines().next()?))
                .map_or("", |p| p.0);
            let name = lock(&self.mounts).get(id).map(|m| m.name.clone());
            error_of(&trouble, &name.unwrap_or_else(|| id.to_owned()))
        });
        self.out.batch(|em| em.response(kind, seq, &props));
    }

    fn run(&self, kind: &str, props: &[Prop], job: &mut Job) -> Result<Vec<Prop>> {
        let text = |name| get(props, name).unwrap_or_default();
        match kind {
            "list" => return self.list(text("place")),
            "info" => return self.info(&lines(props, "places"), job),
            "read" => return self.read(&lines(props, "places"), Path::new(text("to")), job),
            "write" => {
                let files = with_names(props, "paths")?;
                let (sftp, folder) = self.find(text("to"))?;
                let sizes = files.iter().map(|(from, _)| size_here(Path::new(from), 0));
                job.total = Some(sizes.sum());
                let mut left_out = 0;
                for (from, name) in files {
                    left_out += copy_there(
                        &sftp,
                        Path::new(&from),
                        &place::join(&folder, &name),
                        0,
                        job,
                    )?;
                }
                return Ok(left_out_prop(left_out));
            }
            "make" => {
                let (sftp, path) = self.find(text("place"))?;
                if sftp.facts(&path, false).is_ok() {
                    return Err(Trouble::Exists);
                }
                sftp.make_folder(&path)?;
            }
            "move" => {
                let to = text("to");
                let (sftp, folder) = self.find(to)?;
                let computer = self.split(to).map(|p| p.0);
                for (place, name) in with_names(props, "places")? {
                    if self.split(&place).map(|p| p.0) != computer {
                        return Err(Trouble::Unsupported);
                    }
                    let (_, from) = self.find(&place)?;
                    sftp.rename(&from, &place::join(&folder, &name))?;
                }
            }
            "remove" => {
                for place in lines(props, "places") {
                    let (sftp, path) = self.find(&place)?;
                    if path == "/" {
                        return Err(Trouble::Unsupported);
                    }
                    match self.look.removes_folders {
                        true => sftp.remove_file(&path)?,
                        false => remove(&sftp, &path, 0, job)?,
                    }
                }
            }
            _ => return Err(Trouble::Unsupported),
        }
        Ok(Vec::new())
    }

    fn list(&self, place: &str) -> Result<Vec<Prop>> {
        let (sftp, path) = self.find(place)?;
        let mut entries = String::new();
        let mut all = sftp.list(&path)?;
        // There is no other way to say others.
        all.retain(|(name, _)| is_name(name));
        // People want to go into links to folders.
        let links = all.iter().filter(|(_, f)| f.kind == Kind::Link);
        let links: Vec<_> = links.map(|(name, _)| place::join(&path, name)).collect();
        let mut led_to = sftp.follow_all(&links).into_iter();
        for (name, facts) in all {
            let there = match facts.kind {
                Kind::Link => led_to.next().and_then(Result::ok),
                _ => None,
            };
            let facts = there.unwrap_or(facts);
            let what = letter(facts.kind);
            let text = |n: Option<u64>| n.map_or("-".to_owned(), |n| n.to_string());
            let (size, time) = (text(facts.size), text(facts.time));
            let name = uri::encode(name.as_bytes());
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
        let (mut size, mut files) = (0, 0);
        for place in places {
            let (sftp, path) = self.find(place)?;
            let facts = sftp.facts(&path, false)?;
            measure(&sftp, &path, facts, 0, (&mut size, &mut files), job)?;
        }
        Ok(vec![
            val("size", size.to_string()),
            val("files", files.to_string()),
        ])
    }

    fn read(&self, places: &[String], to: &Path, job: &mut Job) -> Result<Vec<Prop>> {
        if !to.is_absolute() {
            return Err(Trouble::Gone);
        }
        let mut made = Vec::new();
        let result = (|| -> Result<u64> {
            let mut left_out = 0;
            if let [one] = places {
                let (sftp, path) = self.find(one)?;
                job.total = sftp.facts(&path, true)?.size;
            }
            for place in places {
                let (sftp, path) = self.find(place)?;
                let id = self.split(place).map_or("", |p| p.0);
                let name = place::above(&path).map_or(id, |(_, name)| name);
                if !is_name(name) {
                    return Err(Trouble::Unsupported);
                }
                let path_here = to.join(name);
                // It isn't ours to remove if it was there before.
                if path_here.symlink_metadata().is_ok() {
                    return Err(Trouble::Exists);
                }
                made.push(path_here.clone());
                // Whoever asks for a link itself wants what is there.
                let facts = sftp.facts(&path, true)?;
                left_out += copy_here(&sftp, &path, facts, &path_here, 0, job)?;
            }
            Ok(left_out)
        })();
        if result.is_err() {
            for path in made {
                let removed = std::fs::remove_dir_all(&path);
                let _ = removed.or_else(|_| std::fs::remove_file(&path));
            }
        }
        Ok(left_out_prop(result?))
    }

    // -- What is shown --------------------------------------------------------------------

    pub fn set_shown(&self, props: &[Prop]) {
        let new = lines(props, "places");
        let mut shown = lock(&self.shown);
        shown.retain(|place, _| new.contains(place));
        for place in new {
            shown.entry(place).or_insert(None);
        }
    }

    /// See whether something has changed in what is shown. SFTP doesn't say so by itself.
    pub fn look(&self) {
        let shown: Vec<_> = lock(&self.shown)
            .iter()
            .map(|(p, f)| (p.clone(), *f))
            .collect();
        let mut changed: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (place, before) in shown {
            let facts = self
                .find(&place)
                .and_then(|(sftp, path)| sftp.facts(&path, true));
            let Ok(facts) = facts else { continue };
            if before.is_some_and(|b| b.time != facts.time)
                && let Some((id, _)) = self.split(&place)
            {
                changed
                    .entry(id.to_owned())
                    .or_default()
                    .push(place.clone());
            }
            if let Some(known) = lock(&self.shown).get_mut(&place) {
                *known = Some(facts);
            }
        }
        let mut mounts = lock(&self.mounts);
        for (id, places) in changed {
            if let Some(mount) = mounts.get_mut(&id) {
                mount.version += 1;
                mount.changed = places;
                self.show(&id, mount);
            }
        }
    }
}

fn letter(kind: Kind) -> char {
    match kind {
        Kind::Folder => 'd',
        Kind::Link => 'l',
        Kind::File | Kind::Other => 'f',
    }
}

fn measure(
    sftp: &Sftp,
    path: &str,
    facts: Facts,
    depth: usize,
    (size, files): (&mut u64, &mut u64),
    job: &mut Job,
) -> Result {
    job.check()?;
    if facts.kind != Kind::Folder {
        *size = size.saturating_add(facts.size.unwrap_or(0));
        *files += 1;
    } else if depth < DEEPEST {
        for (name, facts) in sftp.list(path)?.into_iter().filter(|(n, _)| is_name(n)) {
            let path = place::join(path, &name);
            measure(
                sftp,
                &path,
                facts,
                depth + 1,
                (&mut *size, &mut *files),
                job,
            )?;
        }
    }
    Ok(())
}

/// Copy something to this computer, with all that is in it. Returns how many things were left out.
fn copy_here(
    sftp: &Sftp,
    path: &str,
    facts: Facts,
    to: &Path,
    depth: usize,
    job: &mut Job,
) -> Result<u64> {
    job.check()?;
    match facts.kind {
        Kind::File => {
            // Nothing that is there is ever written over, also if the other side lies about names.
            let mut file = OpenOptions::new().write(true).create_new(true).open(to)?;
            sftp.read(path, &mut file, &mut |bytes| job.go_on(bytes))?;
            Ok(0)
        }
        Kind::Folder if depth < DEEPEST => {
            std::fs::create_dir(to)?;
            let mut left_out = 0;
            for (name, facts) in sftp.list(path)? {
                if !is_name(&name) {
                    left_out += 1;
                    continue;
                }
                let from = place::join(path, &name);
                left_out += copy_here(sftp, &from, facts, &to.join(&name), depth + 1, job)?;
            }
            Ok(left_out)
        }
        // A link would lead to something of this computer.
        Kind::Folder | Kind::Link | Kind::Other => Ok(1),
    }
}

fn size_here(path: &Path, depth: usize) -> u64 {
    let Ok(facts) = path.symlink_metadata() else {
        return 0;
    };
    if !facts.is_dir() || depth >= DEEPEST {
        return if facts.is_file() { facts.len() } else { 0 };
    }
    let files = std::fs::read_dir(path).into_iter().flatten().flatten();
    files.map(|f| size_here(&f.path(), depth + 1)).sum()
}

/// Says how many things couldn't be copied, if there are any
fn left_out_prop(count: u64) -> Vec<Prop> {
    let prop = (count > 0).then(|| val("left-out", count.to_string()));
    prop.into_iter().collect()
}

/// Copy something of this computer there. If it fails, what is there already goes again. Returns how many things were
/// left out.
fn copy_there(sftp: &Sftp, from: &Path, to: &str, depth: usize, job: &mut Job) -> Result<u64> {
    job.check()?;
    // Links that someone wants to copy are followed, but not those inside, as they could lead anywhere.
    let facts = match depth {
        0 => from.metadata(),
        _ => from.symlink_metadata(),
    }?;
    if facts.is_file() {
        sftp.write(&mut File::open(from)?, to, &mut |bytes| job.go_on(bytes))?;
        return Ok(0);
    }
    if !facts.is_dir() || depth >= DEEPEST {
        return Ok(1);
    }
    if sftp.facts(to, false).is_ok() {
        return Err(Trouble::Exists);
    }
    sftp.make_folder(to)?;
    let mut left_out = 0;
    let mut paths: Vec<PathBuf> = Vec::new();
    for file in std::fs::read_dir(from)? {
        paths.push(file?.path());
    }
    for path in paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let result = copy_there(sftp, &path, &place::join(to, &name), depth + 1, job);
        left_out += *result.as_ref().unwrap_or(&0);
        if let Err(e) = result {
            if depth == 0 {
                // We have made this folder ourselves, so nothing else is in it.
                let mut quiet = Job {
                    out: job.out.clone(),
                    work: job.work,
                    stop: Arc::default(),
                    done: 0,
                    total: None,
                    said: None,
                };
                let _ = remove(sftp, to, 0, &mut quiet);
            }
            return Err(e);
        }
    }
    Ok(left_out)
}

fn remove(sftp: &Sftp, path: &str, depth: usize, job: &mut Job) -> Result {
    job.check()?;
    // A link itself goes, and never what it leads to.
    if sftp.facts(path, false)?.kind != Kind::Folder {
        return sftp.remove_file(path);
    }
    if depth >= DEEPEST {
        return Err(Trouble::Unsupported);
    }
    for (name, _) in sftp.list(path)? {
        // An odd name could be another folder.
        if name.contains('/') || matches!(&*name, "" | "." | "..") {
            return Err(Trouble::Unsupported);
        }
        remove(sftp, &place::join(path, &name), depth + 1, job)?;
    }
    sftp.remove_folder(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sftp::tests::{files, server};
    use byo_kit::out::test_out;

    fn source() -> (Source, impl Fn() -> String) {
        let (out, take) = test_out();
        let source = Source::new(out);
        let there = files(&[
            ("/home", None),
            ("/home/ana", None),
            ("/home/ana/a b.txt", Some(&b"hello"[..])),
            ("/home/ana/docs", None),
            ("/home/ana/docs/b.txt", Some(&b"more"[..])),
        ]);
        source.connect(
            "office",
            "Office",
            "/home/ana",
            Arc::new(server(there, 1000)),
            Some(3),
        );
        (source, take)
    }

    fn ask(source: &Source, kind: &str, props: &[Prop]) {
        let job = source.job(props);
        source.answer(kind, 1, props, job);
    }

    #[track_caller]
    fn has(out: &str, all: &[&str]) {
        for one in all {
            assert!(out.contains(one), "no {one} in {out}");
        }
    }

    fn folder(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("byo-remote-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn places_at_the_side() {
        let (source, take) = source();
        let out = take();
        has(
            &out,
            &[
                "+file-mount home-office place=remote://office/home/ana name=Office",
                "+file-mount all-office place=remote://office name",
                " sidebar",
                " quick",
            ],
        );
        source.disconnect("office");
        has(
            &take(),
            &["-file-mount home-office", "-file-mount all-office"],
        );
    }

    #[test]
    fn lists() {
        let (source, take) = source();
        ask(&source, "list", &[val("place", "remote://office/home/ana")]);
        has(&take(), &["f 5 ", " a%20b.txt", "d - ", " docs"]);
        ask(&source, "list", &[val("place", "remote://office/nothing")]);
        has(&take(), &[".list 1 error=gone"]);
        ask(&source, "list", &[val("place", "remote://nas/")]);
        has(&take(), &["error=offline", "Not connected to “nas”"]);
        source.lose("office");
        ask(&source, "list", &[val("place", "remote://office/home")]);
        has(&take(), &["error=offline", "Not connected to “Office”"]);
    }

    #[test]
    fn there_and_back() {
        let (source, take) = source();
        let here = folder("copy");
        let to = val("to", here.to_string_lossy());
        ask(
            &source,
            "read",
            &[val("places", "remote://office/home/ana"), to.clone()],
        );
        let out = take();
        assert!(!out.contains("error"), "{out}");
        assert_eq!(std::fs::read(here.join("ana/a b.txt")).unwrap(), b"hello");
        assert_eq!(std::fs::read(here.join("ana/docs/b.txt")).unwrap(), b"more");
        // What is there stays.
        ask(
            &source,
            "read",
            &[val("places", "remote://office/home/ana"), to],
        );
        has(&take(), &["error=exists"]);
        assert!(here.join("ana/docs/b.txt").exists());
        let paths = val("paths", here.join("ana/docs").to_string_lossy());
        let names = |name: &str| val("names", name);
        let to = val("to", "remote://office/home");
        // Whoever moves something has to know what didn't get there.
        std::os::unix::fs::symlink("b.txt", here.join("ana/docs/link")).unwrap();
        ask(
            &source,
            "write",
            &[paths.clone(), names("less"), to.clone()],
        );
        has(&take(), &["left-out=1"]);
        std::fs::remove_file(here.join("ana/docs/link")).unwrap();
        ask(&source, "write", &[paths.clone(), names("new"), to.clone()]);
        assert!(!take().contains("error"));
        ask(
            &source,
            "info",
            &[val("places", "remote://office/home/new")],
        );
        has(&take(), &["size=4", "files=1"]);
        ask(&source, "write", &[paths.clone(), names("new"), to.clone()]);
        has(&take(), &["error=exists"]);
        ask(&source, "write", &[paths, names("../x"), to]);
        has(&take(), &["error=unsupported"]);
        std::fs::remove_dir_all(here).unwrap();
    }

    #[test]
    fn changes() {
        let (source, take) = source();
        ask(&source, "make", &[val("place", "remote://office/home/new")]);
        let moved = [
            val("places", "remote://office/home/ana/a b.txt"),
            val("names", "c.txt"),
            val("to", "remote://office/home/new"),
        ];
        ask(&source, "move", &moved);
        assert!(!take().contains("error"));
        ask(&source, "list", &[val("place", "remote://office/home/new")]);
        has(&take(), &[" c.txt"]);
        ask(
            &source,
            "remove",
            &[val("places", "remote://office/home/new")],
        );
        ask(&source, "list", &[val("place", "remote://office/home/new")]);
        has(&take(), &["error=gone"]);
        ask(&source, "remove", &[val("places", "remote://office")]);
        has(&take(), &["error=unsupported"]);
    }

    #[test]
    fn stopping() {
        let (source, take) = source();
        let props = [val("places", "remote://office/home"), val("work", "7")];
        let job = source.job(&props);
        source.cancel(&[val("work", "7")]);
        source.answer("remove", 1, &props, job);
        has(&take(), &["error=cancelled"]);
        ask(&source, "list", &[val("place", "remote://office/home")]);
        has(&take(), &[" ana"]);
    }
}

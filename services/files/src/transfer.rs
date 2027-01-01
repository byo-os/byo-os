//! What is done with files if a source has a part in it: copying between places, and archives.
//!
//! What comes from a source first gets into a hidden folder next to where it belongs. So there is
//! never only half of something, and names that are taken already get a number as everywhere.

use std::collections::HashSet;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::folder::Entry;
use crate::ops::{self, Done, Job, Progress, Seen};
use crate::place;
use crate::sources::{Asker, Failure, Scratch, Sources, Who, batches};
use byo_kit::{tr, trc, trn};

type Tell<'a> = &'a mut dyn FnMut(Option<Progress>) -> bool;

pub const ZIP: &str = "application/zip";
pub const TAR: &str = "application/x-compressed-tar";

impl Job {
    /// Whether it has nothing to do with sources
    pub fn is_local(&self) -> bool {
        let all = |paths: &[PathBuf]| paths.iter().all(|p| place::is_local(p));
        match self {
            Self::Copy(paths, to) | Self::Move(paths, to) => all(paths) && place::is_local(to),
            Self::Rename(pairs) => pairs
                .iter()
                .all(|(from, to)| place::is_local(from) && place::is_local(to)),
            Self::Trash(paths) | Self::Delete(paths) => all(paths),
            Self::Extract(..) | Self::Compress(..) | Self::Folder(_) | Self::Fetch(_) => false,
        }
    }

    /// Those that would be gone for good, as there is no trash where they are
    pub fn without_trash(&self) -> bool {
        matches!(self, Self::Trash(paths) if paths.iter().any(|p| !place::is_local(p)))
    }
}

/// A folder next to where something belongs. What is still in it at the end goes with it.
struct Stage(PathBuf);

impl Stage {
    fn new(folder: &Path) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = folder.join(format!(".byo-{}-{number}.part", std::process::id()));
            match fs::create_dir(&path) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                result => return result.map(|()| Self(path)),
            }
        }
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Like `ops::run`, also for places that sources show. `view` is asked if there are questions.
pub fn run(job: &Job, sources: &Sources, view: &str, tell: Tell) -> Done {
    if job.is_local() {
        return ops::run(job, tell);
    }
    let asker = Asker::new(sources, Who::View(view.to_owned()), job.what(), tell);
    let mut work = Work {
        asker,
        done: Done::default(),
        left_out: 0,
    };
    let result = work.run(job);
    work.finish(result)
}

/// A new file with something in it, in a folder of a source
pub fn write_new(
    folder: &Path,
    name: &str,
    mut data: impl Read,
    sources: &Sources,
    view: &str,
    tell: Tell,
) -> Done {
    let asker = Asker::new(sources, Who::View(view.to_owned()), tr!("Pasting"), tell);
    let mut work = Work {
        asker,
        done: Done::default(),
        left_out: 0,
    };
    let mut write = || -> Result {
        let scratch = Scratch::new()?;
        let file = scratch.0.join(name);
        io::copy(&mut data, &mut fs::File::create_new(&file)?)?;
        work.copy_in(&[file], folder)
    };
    let result = write();
    work.finish(result)
}

struct Work<'a> {
    asker: Asker<'a>,
    done: Done,
    left_out: u64,
}

type Result<T = ()> = std::result::Result<T, Failure>;

fn unsupported(text: &str) -> Failure {
    Failure::with("unsupported", text)
}

/// Those that sources show, and those on this computer
fn sorted(paths: &[PathBuf]) -> (Vec<PathBuf>, Vec<PathBuf>) {
    paths.iter().cloned().partition(|p| !place::is_local(p))
}

/// Whether both are in the same archive, on the same server and so on
pub fn is_same_mount(a: &Path, b: &Path) -> bool {
    let root = place::root_of(a);
    root.is_some() && root == place::root_of(b)
}

impl Work<'_> {
    fn finish(self, result: Result) -> Done {
        let mut done = self.done;
        match result {
            Err(e) if e.is_cancelled() => done.error = Some(String::new()),
            Err(e) => done.error = Some(e.text()),
            Ok(()) => {}
        }
        if self.left_out > 0 && done.note.is_none() {
            done.note = Some(trn!(
                "{count} item skipped: special files, or files that belong outside this folder",
                "{count} items skipped: special files, or files that belong outside this folder",
                self.left_out
            ));
        }
        done
    }

    fn run(&mut self, job: &Job) -> Result {
        match job {
            Job::Copy(all, to) => {
                self.copy(all, to)?;
                self.undo_with_trash();
                Ok(())
            }
            Job::Move(all, to) => self.move_to(all, to),
            Job::Rename(pairs) => pairs.iter().try_for_each(|(from, to)| {
                let name = place::name_of(to);
                let folder = to.parent().ok_or_else(|| Failure::new("gone"))?;
                self.rename(from, folder, &name)
            }),
            Job::Delete(all) => {
                let (places, files) = sorted(all);
                self.remove(&places)?;
                self.on_disk(files, Job::Delete)
            }
            Job::Trash(_) => Err(unsupported(tr!("This location has no trash"))),
            Job::Extract(all, to) => all
                .iter()
                .try_for_each(|file| self.extract(file, to.as_deref()))
                .map(|()| self.undo_with_trash()),
            Job::Compress(all, to, kind) => {
                self.compress(all, to, kind)?;
                self.undo_with_trash();
                Ok(())
            }
            Job::Folder(to) => {
                self.must(to, "make")?;
                let name = self.free_names(&[tr!("Untitled Folder").to_owned()], &[true], to)?;
                let path = to.join(&name[0]);
                self.asker.make(&path)?;
                self.done.made.push(path);
                self.done.changed.push(to.clone());
                Ok(())
            }
            Job::Fetch(all) => {
                let (places, _) = sorted(all);
                let mut copies = self.asker.fetch(&places)?.into_iter();
                let copy = |file: &PathBuf| match place::is_local(file) {
                    true => Some(file.clone()),
                    false => copies.next(),
                };
                self.done.copies = all.iter().filter_map(copy).collect();
                Ok(())
            }
        }
    }

    /// What is made on this computer can be put into the trash again.
    fn undo_with_trash(&mut self) {
        let made = &self.done.made;
        if !made.is_empty() && made.iter().all(|p| place::is_local(p)) {
            self.done.undo = Some(Job::Trash(made.clone()));
        }
    }

    /// Say what can't be done before it takes long to find that out.
    fn must(&self, place: &Path, what: &str) -> Result {
        if self.asker.sources.can(place, what) {
            return Ok(());
        }
        let name = place::name_of(&place::root_of(place).unwrap_or_default());
        Err(Failure::with(
            "read-only",
            tr!("“{name}” can’t be modified", name),
        ))
    }

    /// Files that are on this computer, as always
    fn on_disk(&mut self, files: Vec<PathBuf>, job: impl FnOnce(Vec<PathBuf>) -> Job) -> Result {
        if files.is_empty() {
            return Ok(());
        }
        let done = ops::run(&job(files), &mut *self.asker.tell);
        self.done.made.extend(done.made);
        match done.error {
            None => Ok(()),
            Some(e) if e.is_empty() => Err(Failure::new("cancelled")),
            Some(e) => Err(Failure::with("failed", e)),
        }
    }

    /// Names that nothing has yet in a folder of a source
    fn free_names(&mut self, names: &[String], folders: &[bool], to: &Path) -> Result<Vec<String>> {
        let there = self.asker.list(to, |_| ())?;
        // Not everywhere, `a` is something else than `A`.
        let mut taken: HashSet<String> = there.iter().map(|e| e.name.to_lowercase()).collect();
        let mut free = Vec::new();
        for (name, is_folder) in names.iter().zip(folders) {
            let mut all = place::names(name, *is_folder);
            let name = all.find(|n| !taken.contains(&n.to_lowercase()));
            let name = name.ok_or_else(|| Failure::new("exists"))?;
            taken.insert(name.to_lowercase());
            free.push(name);
        }
        Ok(free)
    }

    // -- Copying and moving -------------------------------------------------------

    fn copy(&mut self, all: &[PathBuf], to: &Path) -> Result {
        if all.iter().any(|from| place::is_inside(to, from)) {
            return Err(unsupported(tr!("A folder can’t be placed inside itself")));
        }
        let (places, files) = sorted(all);
        if place::is_local(to) {
            self.copy_out(&places, to)?;
            return self.on_disk(files, |files| Job::Copy(files, to.to_owned()));
        }
        self.copy_between(&places, to)?;
        self.copy_in(&files, to)
    }

    /// From sources to this computer
    fn copy_out(&mut self, places: &[PathBuf], to: &Path) -> Result {
        for batch in batches(places) {
            let stage = Stage::new(to)?;
            self.left_out += self.asker.read(&batch, &stage.0)?;
            for place in &batch {
                let name = place::name_of(place);
                let made = ops::put_into(to, &name, &stage.0.join(&name))?;
                self.done.made.push(made);
            }
        }
        Ok(())
    }

    /// From this computer to a source
    fn copy_in(&mut self, files: &[PathBuf], to: &Path) -> Result {
        if files.is_empty() {
            return Ok(());
        }
        self.must(to, "write")?;
        let names: Vec<String> = files.iter().map(|f| place::name_of(f)).collect();
        let folders: Vec<bool> = files.iter().map(|f| f.is_dir()).collect();
        let names = self.free_names(&names, &folders, to)?;
        self.left_out += self.asker.write(files, &names, to)?;
        self.done.made.extend(names.iter().map(|n| to.join(n)));
        self.done.changed.push(to.to_owned());
        Ok(())
    }

    /// From a source to the same or another one, over this computer
    fn copy_between(&mut self, places: &[PathBuf], to: &Path) -> Result {
        if places.is_empty() {
            return Ok(());
        }
        self.must(to, "write")?;
        for batch in batches(places) {
            let scratch = Scratch::new()?;
            self.left_out += self.asker.read(&batch, &scratch.0)?;
            let copies = batch.iter().map(|p| scratch.0.join(place::name_of(p)));
            self.copy_in(&copies.collect::<Vec<_>>(), to)?;
        }
        Ok(())
    }

    fn move_to(&mut self, all: &[PathBuf], to: &Path) -> Result {
        let is_there = |p: &PathBuf| p.parent() == Some(to);
        let all: Vec<PathBuf> = all.iter().filter(|p| !is_there(p)).cloned().collect();
        if all.iter().any(|from| place::is_inside(to, from)) {
            return Err(unsupported(tr!("A folder can’t be placed inside itself")));
        }
        let (near, far): (Vec<_>, Vec<_>) = all
            .into_iter()
            .partition(|from| is_same_mount(from, to) && self.asker.sources.can(to, "move"));
        for from in near {
            self.rename(&from, to, &place::name_of(&from))?;
        }
        let (places, files) = sorted(&far);
        if let Some(place) = places.first() {
            // Otherwise it would be a copy, which isn't what was asked for.
            self.must(place, "remove")?;
        }
        self.copy(&places, to)?;
        // What wasn't copied would be gone.
        match self.left_out {
            0 => self.remove(&places)?,
            _ => self.keep_originals(),
        }
        if place::is_local(to) {
            return self.on_disk(files, |files| Job::Move(files, to.to_owned()));
        }
        let before = self.left_out;
        let seen: Vec<Seen> = files
            .iter()
            .map(|f| Seen::of(f))
            .collect::<io::Result<_>>()?;
        self.copy_in(&files, to)?;
        if self.left_out > before {
            self.keep_originals();
            return Ok(());
        }
        for (file, seen) in files.iter().zip(seen) {
            seen.check(file)
                .map_err(|e| Failure::with("failed", format!("“{}”: {e}", place::name_of(file))))?;
        }
        // They are safe now.
        let made = std::mem::take(&mut self.done.made);
        let result = self.on_disk(files, Job::Delete);
        self.done.made = made;
        result
    }

    /// Some of it couldn't be copied, so it is a copy and not a move.
    fn keep_originals(&mut self) {
        let text = tr!("Some items couldn’t be copied, so the originals were kept");
        self.done.note = Some(text.to_owned());
    }

    /// Another name or folder in the same source
    fn rename(&mut self, from: &Path, folder: &Path, name: &str) -> Result {
        if !is_same_mount(from, folder) {
            return Err(unsupported(tr!(
                "Items can’t be moved between these locations"
            )));
        }
        let moves = self.asker.sources.can(from, "move");
        if !moves {
            self.must(from, "remove")?;
        }
        let before = from.parent().map(Path::to_owned).unwrap_or_default();
        // The same with other letters isn't taken by something else.
        let is_same =
            before == folder && place::name_of(from).to_lowercase() == name.to_lowercase();
        let names = match is_same {
            true => vec![name.to_owned()],
            false => self.free_names(&[name.to_owned()], &[false], folder)?,
        };
        let from = from.to_owned();
        if moves {
            self.asker
                .change(std::slice::from_ref(&from), &names, folder)?;
        } else {
            let scratch = Scratch::new()?;
            let left_out = self.asker.read(std::slice::from_ref(&from), &scratch.0)?;
            if left_out > 0 {
                let text = tr!("It contains items that can’t be copied");
                return Err(Failure::with("failed", text));
            }
            let copy = scratch.0.join(place::name_of(&from));
            if self.asker.write(&[copy], &names, folder)? > 0 {
                self.done.made.push(folder.join(&names[0]));
                self.done.changed.push(folder.to_owned());
                self.keep_originals();
                return Ok(());
            }
            self.asker.remove(std::slice::from_ref(&from))?;
        }
        let new = folder.join(&names[0]);
        self.done.changed.extend([before, folder.to_owned()]);
        self.done.made.push(new.clone());
        let pair = (new, from);
        match &mut self.done.undo {
            Some(Job::Rename(pairs)) => pairs.push(pair),
            undo => *undo = Some(Job::Rename(vec![pair])),
        }
        Ok(())
    }

    fn remove(&mut self, places: &[PathBuf]) -> Result {
        let Some(first) = places.first() else {
            return Ok(());
        };
        self.must(first, "remove")?;
        self.asker.remove(places)?;
        let folders = places.iter().filter_map(|p| p.parent());
        self.done.changed.extend(folders.map(Path::to_owned));
        Ok(())
    }

    // -- Archives -----------------------------------------------------------------

    /// All that is in an archive. If that is only one thing, it doesn't need a folder of its own.
    fn extract(&mut self, file: &Path, to: Option<&Path>) -> Result {
        let mount = match place::is_local(file) {
            true => {
                let kind = Entry::of(file).ok_or_else(|| Failure::new("gone"))?.kind;
                self.asker.sources.mount_for(kind, file)
            }
            // With a line at the end, what is in it is meant, and not the archive itself.
            false => Some(file.join("")),
        };
        let mount =
            mount.ok_or_else(|| unsupported(tr!("This type of archive isn’t supported")))?;
        let next = file.parent().unwrap_or(file);
        let folder = to.unwrap_or(next);
        if !place::is_local(folder) {
            return Err(unsupported(tr!(
                "Archives can only be extracted to a folder on this computer"
            )));
        }
        let stage = Stage::new(folder)?;
        self.left_out += self.asker.read(std::slice::from_ref(&mount), &stage.0)?;
        let name = place::name_of(&mount);
        let inside = stage.0.join(&name);
        let mut single = None;
        if inside.is_dir() {
            let all: Vec<_> = fs::read_dir(&inside)?.collect::<io::Result<_>>()?;
            match &all[..] {
                [] => return Err(Failure::with("gone", tr!("This archive is empty"))),
                [one] => single = Some(one.path()),
                _ => {}
            }
        }
        let made = match single {
            Some(one) => ops::put_into(folder, &place::name_of(&one), &one)?,
            None => ops::put_into(folder, place::stem(&name), &inside)?,
        };
        self.done.made.push(made);
        Ok(())
    }

    fn compress(&mut self, all: &[PathBuf], to: &Path, kind: &str) -> Result {
        if !place::is_local(to) {
            return Err(unsupported(tr!(
                "Archives can only be created on this computer"
            )));
        }
        let files = match all.iter().all(|p| place::is_local(p)) {
            true => all.to_vec(),
            false => {
                return Err(unsupported(tr!("Copy these items to this computer first")));
            }
        };
        let end = match kind {
            TAR => "tar.gz",
            _ => "zip",
        };
        let name = match &files[..] {
            [one] => place::name_of(one),
            _ => trc!("file", "Archive").to_owned(),
        };
        let name = format!("{name}.{end}");
        let stage = Stage::new(to)?;
        let new = stage.0.join(&name);
        self.asker.create(&files, &new, kind)?;
        self.done.made.push(ops::put_into(to, &name, &new)?);
        Ok(())
    }
}

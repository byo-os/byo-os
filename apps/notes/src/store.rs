//! The files of the notes: a folder with folders, in which each note is a file with Markdown.
//!
//! Others can change them at any time. So nothing is ever written over something that wasn't seen
//! here before, and a file is always either the old or the new one.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use jiff::Timestamp;

use crate::note::{self, Content};
use crate::{names, search};

/// Where notes are that were deleted
pub const DELETED: &str = "Recently deleted";

/// How long they stay there
const KEPT: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// Larger files aren't notes, and nobody could write in them.
pub const LARGEST: u64 = 4 << 20;

/// How many folders there can be in each other
const DEEPEST: usize = 8;

#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub path: PathBuf,
    /// With `/` between folders, and empty for the one with everything in it
    pub folder: String,
    pub title: String,
    /// What comes after the title
    pub words: String,
    pub text: String,
    /// The same, for looking for something
    pub folded: String,
    pub is_pinned: bool,
    pub modified: SystemTime,
    pub deleted: Option<Timestamp>,
    /// It isn't text, or there is too much of it.
    pub is_strange: bool,
    size: u64,
}

impl Note {
    pub fn is_deleted(&self) -> bool {
        self.folder == DELETED
    }
}

/// What became of a note that was saved
#[derive(Debug, PartialEq)]
pub enum Saved {
    Done,
    /// Someone else has changed it as well, so this one is in another file now.
    Beside(PathBuf),
}

pub struct Store {
    root: PathBuf,
    pub notes: Vec<Note>,
    /// Without the one for those that were deleted
    pub folders: Vec<String>,
}

fn is_note(path: &Path) -> bool {
    let end = path.extension().and_then(|e| e.to_str());
    end.is_some_and(|e| ["md", "markdown"].iter().any(|k| e.eq_ignore_ascii_case(k)))
}

fn stem(path: &Path) -> String {
    let name = path.file_stem().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// The text of a file, or `None` if it isn't one for us
fn read_text(path: &Path) -> io::Result<Option<String>> {
    if fs::metadata(path)?.len() > LARGEST {
        return Ok(None);
    }
    Ok(String::from_utf8(fs::read(path)?).ok())
}

/// Write a file so that it is either the old or the new one, even if the power fails.
pub fn write(path: &Path, text: &str) -> io::Result<()> {
    // Links stay links.
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let new = path.with_file_name(format!(".{name}.new"));
    let result = (|| {
        let mut file = File::create(&new)?;
        if let Ok(old) = fs::metadata(&path) {
            // Not every disk has permissions.
            let _ = file.set_permissions(old.permissions());
        }
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::rename(&new, &path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&new);
    }
    result
}

/// Say that it was changed at another time, for things that don't change a note for people.
fn set_time(path: &Path, time: SystemTime) {
    let result = File::options()
        .write(true)
        .open(path)
        .and_then(|f| f.set_modified(time));
    if let Err(e) = result {
        tracing::warn!("can't keep the time of {}: {e}", path.display());
    }
}

/// To tell whether something is still the same after a crash
pub fn hash(text: &str) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    format!("{:x}", hasher.finish())
}

/// What is in a folder, without what is hidden
fn entries(folder: &Path) -> Vec<PathBuf> {
    let all = fs::read_dir(folder).into_iter().flatten().flatten();
    let paths = all.map(|e| e.path());
    let is_shown = |p: &PathBuf| {
        let name = p.file_name().and_then(|n| n.to_str());
        name.is_some_and(|n| !n.starts_with('.'))
    };
    let mut paths: Vec<_> = paths.filter(is_shown).collect();
    paths.sort_by(|a, b| byo_kit::find::compare_names(&stem(a), &stem(b)));
    paths
}

impl Store {
    pub fn folder() -> PathBuf {
        let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
        let data = data.filter(|d| d.is_absolute());
        let data = data.unwrap_or_else(|| byo_kit::folders::home().join(".local/share"));
        data.join("byo-os/notes")
    }

    pub fn new(root: PathBuf) -> Self {
        if let Err(e) = fs::create_dir_all(&root) {
            tracing::error!("can't make {}: {e}", root.display());
        }
        // Others say where files really are, such as whoever watches them.
        let root = fs::canonicalize(&root).unwrap_or(root);
        Self {
            root,
            notes: Vec::new(),
            folders: Vec::new(),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn note(&self, path: &Path) -> Option<&Note> {
        self.notes.iter().find(|n| n.path == path)
    }

    fn place(&self, folder: &str) -> PathBuf {
        match folder {
            "" => self.root.clone(),
            folder => self.root.join(folder),
        }
    }

    /// The folder that a file is in, as notes have it
    fn folder_of(&self, path: &Path) -> String {
        let folder = path.parent().and_then(|p| p.strip_prefix(&self.root).ok());
        let folder = folder.and_then(Path::to_str).unwrap_or_default();
        folder.to_owned()
    }

    /// Look at the files again. Returns whether something is different.
    pub fn refresh(&mut self) -> bool {
        let old = std::mem::take(&mut self.notes);
        let count = old.len();
        let mut known: HashMap<PathBuf, Note> =
            old.into_iter().map(|n| (n.path.clone(), n)).collect();
        let mut found = Found::default();
        self.walk(&self.root, "", 0, &mut known, &mut found);
        self.notes = found.notes;
        let is_new = found.is_new || self.notes.len() != count || self.folders != found.folders;
        self.folders = found.folders;
        is_new
    }

    fn walk(
        &self,
        folder: &Path,
        name: &str,
        depth: usize,
        known: &mut HashMap<PathBuf, Note>,
        found: &mut Found,
    ) {
        for path in entries(folder) {
            let Ok(kind) = fs::symlink_metadata(&path).map(|m| m.file_type()) else {
                continue;
            };
            // Links to folders could go around in circles.
            if kind.is_dir() {
                let own = path.file_name().and_then(|n| n.to_str());
                let inside = match (own, name) {
                    (Some(own), "") => own.to_owned(),
                    (Some(own), name) => format!("{name}/{own}"),
                    (None, _) => continue,
                };
                if inside != DELETED {
                    found.folders.push(inside.clone());
                }
                if depth < DEEPEST {
                    self.walk(&path, &inside, depth + 1, known, found);
                }
                continue;
            }
            let Ok(data) = fs::metadata(&path) else {
                continue;
            };
            if !data.is_file() || !is_note(&path) {
                continue;
            }
            let modified = data.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let old = known.remove(&path);
            let old = old.filter(|n| n.modified == modified && n.size == data.len());
            let note = old.map_or_else(
                || {
                    found.is_new = true;
                    let folder = name.to_owned();
                    load(path, folder, modified, data.len())
                },
                Some,
            );
            found.notes.extend(note);
        }
    }

    /// A file that isn't there yet, for a note with that title. It is empty.
    fn reserve(&self, folder: &str, name: &str) -> io::Result<PathBuf> {
        let place = self.place(folder);
        fs::create_dir_all(&place)?;
        // Some disks take large and small letters for the same.
        let taken: HashSet<String> = entries(&place)
            .iter()
            .map(|p| stem(p).to_lowercase())
            .collect();
        let mut more: HashSet<String> = HashSet::new();
        loop {
            let name = names::free(name, |n| {
                let n = n.to_lowercase();
                taken.contains(&n) || more.contains(&n)
            });
            let path = place.join(format!("{name}.md"));
            match File::options().write(true).create_new(true).open(&path) {
                Ok(_) => return Ok(path),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    if !more.insert(name.to_lowercase()) {
                        return Err(e);
                    }
                }
                Err(e) => return Err(e),
            }
        }
    }

    pub fn create(&self, folder: &str, title: &str, text: &str) -> io::Result<PathBuf> {
        let path = self.reserve(folder, &names::of_title(title))?;
        self.fill(path, text)
    }

    /// Write into a file that was just made, or take it away again.
    fn fill(&self, path: PathBuf, text: &str) -> io::Result<PathBuf> {
        match write(&path, text) {
            Ok(()) => Ok(path),
            Err(e) => {
                let _ = fs::remove_file(&path);
                Err(e)
            }
        }
    }

    /// `base` is what was in the file when it was read or written the last time.
    pub fn save(&self, path: &Path, base: &str, text: &str) -> io::Result<Saved> {
        self.save_if(path, |now| now == base, text)
    }

    /// The same after a crash, with the [`hash`] of what was in the file
    pub fn recover(&self, path: &Path, base: &str, text: &str) -> io::Result<Saved> {
        if path.strip_prefix(&self.root).is_err() || !is_note(path) {
            return Err(io::Error::other("This isn’t a note."));
        }
        self.save_if(path, |now| hash(now) == base, text)
    }

    fn save_if(
        &self,
        path: &Path,
        is_known: impl Fn(&str) -> bool,
        text: &str,
    ) -> io::Result<Saved> {
        match fs::read(path) {
            Ok(now) if now == text.as_bytes() => return Ok(Saved::Done),
            Ok(now) if std::str::from_utf8(&now).is_ok_and(&is_known) => {}
            Ok(_) => {
                let folder = self.folder_of(path);
                let beside = self.reserve(&folder, &stem(path))?;
                return Ok(Saved::Beside(self.fill(beside, text)?));
            }
            // What was written here is worth more than that someone has deleted it.
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if let Some(folder) = path.parent() {
                    fs::create_dir_all(folder)?;
                }
            }
            Err(e) => return Err(e),
        }
        write(path, text)?;
        Ok(Saved::Done)
    }

    /// Give a file the name of the title, if it had that of the old one. Returns where it is now.
    pub fn rename(&self, path: &Path, old_title: &str, title: &str) -> io::Result<PathBuf> {
        let name = stem(path);
        if names::fits(&name, title) || !names::fits(&name, old_title) {
            return Ok(path.to_owned());
        }
        let wanted = names::of_title(title);
        let new = path.with_file_name(format!("{wanted}.md"));
        let is_there = || entries(&self.place(&self.folder_of(path))).contains(&new);
        // Where these are the same, it is only in the way of itself.
        if wanted.to_lowercase() == name.to_lowercase() && !is_there() {
            fs::rename(path, &new)?;
            return Ok(new);
        }
        let new = self.reserve(&self.folder_of(path), &wanted)?;
        self.replace(path, new)
    }

    /// Put a file to where one was just made for it.
    fn replace(&self, path: &Path, new: PathBuf) -> io::Result<PathBuf> {
        match fs::rename(path, &new) {
            Ok(()) => Ok(new),
            Err(e) => {
                let _ = fs::remove_file(&new);
                Err(e)
            }
        }
    }

    pub fn move_to(&self, path: &Path, folder: &str) -> io::Result<PathBuf> {
        if self.folder_of(path) == folder {
            return Ok(path.to_owned());
        }
        let new = self.reserve(folder, &stem(path))?;
        let new = self.replace(path, new)?;
        // It isn't deleted any more.
        if self.folder_of(path) == DELETED
            && let Err(e) = self.change(&new, |c| c.front.set_restored())
        {
            tracing::warn!("can't change {}: {e}", new.display());
        }
        Ok(new)
    }

    pub fn duplicate(&self, path: &Path) -> io::Result<PathBuf> {
        let new = self.reserve(&self.folder_of(path), &stem(path))?;
        match fs::copy(path, &new) {
            Ok(_) => Ok(new),
            Err(e) => {
                let _ = fs::remove_file(&new);
                Err(e)
            }
        }
    }

    /// Change what is said about a note, but not when it was changed.
    fn change(&self, path: &Path, change: impl FnOnce(&mut Content)) -> io::Result<()> {
        let time = fs::metadata(path)?.modified()?;
        let Some(text) = read_text(path)? else {
            return Err(io::Error::other("This isn’t a text file."));
        };
        let mut content = Content::read(&text);
        change(&mut content);
        write(path, &content.write())?;
        set_time(path, time);
        Ok(())
    }

    pub fn set_pinned(&self, path: &Path, is_pinned: bool) -> io::Result<()> {
        self.change(path, |c| c.front.set_pinned(is_pinned))
    }

    /// Returns where it can be put back from.
    pub fn delete(&self, path: &Path, now: Timestamp) -> io::Result<PathBuf> {
        let from = self.folder_of(path);
        if from == DELETED {
            return Ok(path.to_owned());
        }
        let new = self.move_to(path, DELETED)?;
        // Without that, it stays there until someone deletes it for good.
        if let Err(e) = self.change(&new, |c| c.front.set_deleted(now, &from)) {
            tracing::warn!("can't say when {} was deleted: {e}", new.display());
        }
        Ok(new)
    }

    pub fn restore(&self, path: &Path) -> io::Result<PathBuf> {
        if self.folder_of(path) != DELETED {
            return Ok(path.to_owned());
        }
        let from = read_text(path)?.map(|t| Content::read(&t).front.from());
        let folder = from.unwrap_or_default();
        // It is only what is written in a file.
        let is_inside = folder
            .split('/')
            .all(|p| names::of_folder(p).is_some_and(|n| n == p));
        let is_there = self.folders.contains(&folder);
        let folder = match (is_inside || is_there) && folder != DELETED {
            true => folder,
            false => String::new(),
        };
        self.move_to(path, &folder)
    }

    /// For good. Only what was deleted before can be.
    pub fn remove(&self, path: &Path) -> io::Result<()> {
        match self.folder_of(path) == DELETED {
            true => fs::remove_file(path),
            false => Err(io::Error::other(
                "Only deleted notes can be deleted permanently.",
            )),
        }
    }

    /// Take away a note that was just made, and that nobody has written anything into.
    pub fn remove_empty(&self, path: &Path) -> io::Result<()> {
        match fs::read(path)?.is_empty() {
            true => fs::remove_file(path),
            false => Ok(()),
        }
    }

    /// Those that were deleted a month ago go. Returns whether there were some.
    pub fn purge(&self, now: Timestamp) -> bool {
        let is_old = |n: &&Note| {
            n.is_deleted()
                && n.deleted
                    .is_some_and(|at| now.duration_since(at).unsigned_abs() > KEPT && at < now)
        };
        let old = self.notes.iter().filter(is_old);
        let mut has_some = false;
        for note in old {
            match self.remove(&note.path) {
                Ok(()) => has_some = true,
                Err(e) => tracing::warn!("can't delete {}: {e}", note.path.display()),
            }
        }
        has_some
    }

    fn free_folder(&self, inside: &str, name: &str) -> String {
        let whole = |n: &str| match inside {
            "" => n.to_owned(),
            inside => format!("{inside}/{n}"),
        };
        let name = names::free(name, |n| {
            let is_same = |f: &String| f.to_lowercase() == whole(n).to_lowercase();
            self.folders.iter().any(is_same)
                || n.to_lowercase() == DELETED.to_lowercase()
                || self.place(&whole(n)).exists()
        });
        whole(&name)
    }

    pub fn add_folder(&self) -> io::Result<String> {
        let folder = self.free_folder("", "New Folder");
        fs::create_dir(self.place(&folder))?;
        Ok(folder)
    }

    /// Returns what it is called now, which can have a number.
    pub fn rename_folder(&self, folder: &str, name: &str) -> io::Result<String> {
        let (inside, old) = folder.rsplit_once('/').unwrap_or(("", folder));
        let Some(name) = names::of_folder(name).filter(|n| n != old) else {
            return Ok(folder.to_owned());
        };
        let new = match name.to_lowercase() == old.to_lowercase() {
            true if inside.is_empty() => name,
            true => format!("{inside}/{name}"),
            false => self.free_folder(inside, &name),
        };
        fs::rename(self.place(folder), self.place(&new))?;
        Ok(new)
    }

    /// Delete all notes in a folder, and it, unless there is something else in it. Returns where
    /// the notes are now.
    pub fn delete_folder(&self, folder: &str, now: Timestamp) -> io::Result<Vec<PathBuf>> {
        if folder.is_empty() || folder == DELETED {
            return Err(io::Error::other("This folder can’t be deleted."));
        }
        let start = format!("{folder}/");
        let is_inside = |f: &str| f == folder || f.starts_with(&start);
        let notes = self.notes.iter().filter(|n| is_inside(&n.folder));
        let deleted = notes.map(|n| self.delete(&n.path, now));
        let deleted = deleted.collect::<io::Result<Vec<_>>>()?;
        let mut folders: Vec<_> = self.folders.iter().filter(|f| is_inside(f)).collect();
        folders.sort_by_key(|f| std::cmp::Reverse(f.len()));
        for folder in folders {
            // This only works if it is empty, which is as it should be.
            if let Err(e) = fs::remove_dir(self.place(folder)) {
                tracing::info!("{folder} stays: {e}");
            }
        }
        Ok(deleted)
    }
}

#[derive(Default)]
struct Found {
    notes: Vec<Note>,
    folders: Vec<String>,
    is_new: bool,
}

/// `None` if it is gone already.
fn load(path: PathBuf, folder: String, modified: SystemTime, size: u64) -> Option<Note> {
    let text = match read_text(&path) {
        Ok(text) => text,
        Err(e) => {
            tracing::warn!("can't read {}: {e}", path.display());
            return None;
        }
    };
    let is_strange = text.is_none();
    let content = Content::read(&text.unwrap_or_default());
    let value = content.rich.value();
    Some(Note {
        folder,
        title: match is_strange {
            true => stem(&path),
            false => note::title(&content.rich),
        },
        words: note::first_words(&content.rich),
        folded: search::fold(&value),
        text: value,
        is_pinned: content.front.is_pinned(),
        modified,
        deleted: content.front.deleted(),
        is_strange,
        size,
        path,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Test(Store);

    impl Drop for Test {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0.root);
        }
    }

    impl Test {
        fn new(name: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("byo-notes-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            Self(Store::new(root))
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.root.join(name)
        }

        fn names(&mut self) -> Vec<String> {
            self.0.refresh();
            let name = |n: &Note| {
                let path = n.path.strip_prefix(&self.0.root).unwrap();
                path.to_str().unwrap().to_owned()
            };
            let mut names: Vec<_> = self.0.notes.iter().map(name).collect();
            names.sort();
            names
        }
    }

    fn time(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    #[test]
    fn names_of_files() {
        let mut t = Test::new("names");
        let a = t.0.create("", "A/B?", "A/B?\n").unwrap();
        assert_eq!(a, t.path("A B.md"));
        t.0.create("", "a b", "x").unwrap();
        t.0.create("Work", "a b", "y").unwrap();
        assert_eq!(t.names(), ["A B.md", "Work/a b.md", "a b 2.md"]);
        assert_eq!(t.0.folders, ["Work"]);

        // With another title, and one that differs in large letters only
        let b = t.0.rename(&a, "A/B?", "C").unwrap();
        assert_eq!(b, t.path("C.md"));
        let c = t.0.rename(&b, "C", "c").unwrap();
        assert_eq!(c, t.path("c.md"));
        // Someone has chosen that name.
        fs::write(t.path("2026-12-24.md"), "Dinner").unwrap();
        let own = t.path("2026-12-24.md");
        assert_eq!(t.0.rename(&own, "Dinner", "Lunch").unwrap(), own);
    }

    #[test]
    fn what_there_is() {
        let mut t = Test::new("reading");
        fs::create_dir_all(t.path("Work/Ideas")).unwrap();
        fs::write(
            t.path("Work/Ideas/x.md"),
            "---\npinned: true\n---\n# Hé\nllo",
        )
        .unwrap();
        fs::write(t.path("picture.png"), "x").unwrap();
        fs::write(t.path(".hidden.md"), "x").unwrap();
        fs::write(t.path("bad.MD"), b"\xff\xfe").unwrap();
        assert!(t.0.refresh() && !t.0.refresh());
        assert_eq!(t.0.folders, ["Work", "Work/Ideas"]);
        let note = t.0.note(&t.path("Work/Ideas/x.md")).unwrap();
        assert_eq!((&*note.title, &*note.words), ("Hé", "llo"));
        assert_eq!((&*note.folder, note.is_pinned), ("Work/Ideas", true));
        assert_eq!(note.folded, "he\nllo");
        assert!(t.0.note(&t.path("bad.MD")).unwrap().is_strange);
        fs::write(t.path("Work/Ideas/x.md"), "Something else").unwrap();
        assert!(t.0.refresh());
        fs::remove_file(t.path("Work/Ideas/x.md")).unwrap();
        assert!(t.0.refresh() && t.0.notes.len() == 1);
    }

    #[test]
    fn changed_here_and_there() {
        let mut t = Test::new("conflict");
        let path = t.0.create("", "A", "A\n").unwrap();
        assert_eq!(t.0.save(&path, "A\n", "A\nb\n").unwrap(), Saved::Done);
        fs::write(&path, "A\nthey\n").unwrap();
        let saved = t.0.save(&path, "A\nb\n", "A\nwe\n").unwrap();
        assert_eq!(saved, Saved::Beside(t.path("A 2.md")));
        assert_eq!(fs::read_to_string(&path).unwrap(), "A\nthey\n");
        assert_eq!(fs::read_to_string(t.path("A 2.md")).unwrap(), "A\nwe\n");
        // Both have written the same.
        assert_eq!(t.0.save(&path, "x", "A\nthey\n").unwrap(), Saved::Done);
        // Someone has deleted it, with its folder.
        let inside = t.0.create("Work", "B", "B").unwrap();
        fs::remove_dir_all(t.path("Work")).unwrap();
        assert_eq!(t.0.save(&inside, "B", "B!").unwrap(), Saved::Done);
        assert_eq!(fs::read_to_string(&inside).unwrap(), "B!");
        // After a crash
        let base = hash("B!");
        assert_eq!(t.0.recover(&inside, &base, "B?").unwrap(), Saved::Done);
        let saved = t.0.recover(&inside, &base, "B.").unwrap();
        assert_eq!(saved, Saved::Beside(t.path("Work/B 2.md")));
        assert!(t.0.recover(Path::new("/etc/x.md"), "", "").is_err());
        assert_eq!(t.names().len(), 4);
    }

    #[test]
    fn deleting() {
        let mut t = Test::new("deleting");
        let a = t.0.create("Work", "A", "A\n").unwrap();
        let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        set_time(&a, old);
        let gone = t.0.delete(&a, time("2026-12-01T10:00:00Z")).unwrap();
        assert_eq!(t.names(), ["Recently deleted/A.md"]);
        let note = t.0.note(&gone).unwrap();
        assert!(note.is_deleted() && note.modified == old && note.deleted.is_some());
        assert_eq!(t.0.folders, ["Work"]);
        assert!(t.0.remove(&a).is_err());

        fs::remove_dir(t.path("Work")).unwrap();
        assert_eq!(t.0.restore(&gone).unwrap(), a);
        assert_eq!(fs::read_to_string(&a).unwrap(), "A\n");

        let gone = t.0.delete(&a, time("2026-12-01T10:00:00Z")).unwrap();
        // Someone else has put this there, so nobody knows since when it is there.
        fs::write(t.path("Recently deleted/B.md"), "B").unwrap();
        t.0.refresh();
        assert!(!t.0.purge(time("2026-12-30T10:00:00Z")) && gone.exists());
        assert!(t.0.purge(time("2027-01-02T10:00:00Z")) && !gone.exists());
        assert_eq!(t.names(), ["Recently deleted/B.md"]);
        // It can't get out of our folder.
        let bad = "---\ndeleted-from: \"../../x\"\n---\nC\n";
        fs::write(t.path("Recently deleted/C.md"), bad).unwrap();
        let path = t.path("Recently deleted/C.md");
        assert_eq!(t.0.restore(&path).unwrap(), t.path("C.md"));
    }

    #[test]
    fn folders() {
        let mut t = Test::new("folders");
        assert_eq!(t.0.add_folder().unwrap(), "New Folder");
        t.0.refresh();
        assert_eq!(t.0.add_folder().unwrap(), "New Folder 2");
        t.0.refresh();
        let work = t.0.rename_folder("New Folder 2", "Work: 1").unwrap();
        assert_eq!(work, "Work 1");
        t.0.refresh();
        assert_eq!(
            t.0.rename_folder("Work 1", "new folder").unwrap(),
            "new folder 2"
        );
        t.0.refresh();
        assert_eq!(
            t.0.rename_folder("New Folder", "Recently deleted").unwrap(),
            "Recently deleted 2"
        );
        t.0.create("new folder 2", "A", "A").unwrap();
        t.0.create("new folder 2/in", "B", "B").unwrap();
        t.0.refresh();
        let deleted =
            t.0.delete_folder("new folder 2", time("2026-12-01T10:00:00Z"))
                .unwrap();
        assert_eq!(deleted.len(), 2);
        assert_eq!(
            t.names(),
            ["Recently deleted/A.md", "Recently deleted/B.md"]
        );
        assert_eq!(t.0.folders, ["Recently deleted 2"]);
        assert!(t.0.delete_folder("", time("2026-12-01T10:00:00Z")).is_err());
    }

    #[test]
    fn copies() {
        let mut t = Test::new("copies");
        let a = t.0.create("", "A", "A\n").unwrap();
        assert_eq!(t.0.duplicate(&a).unwrap(), t.path("A 2.md"));
        t.0.set_pinned(&a, true).unwrap();
        t.0.refresh();
        assert!(t.0.note(&a).unwrap().is_pinned);
        assert_eq!(
            fs::read_to_string(&a).unwrap(),
            "---\npinned: true\n---\nA\n"
        );
        assert_eq!(t.0.move_to(&a, "Work").unwrap(), t.path("Work/A.md"));
        let empty = t.0.create("", "", "").unwrap();
        t.0.remove_empty(&empty).unwrap();
        assert_eq!(t.names(), ["A 2.md", "Work/A.md"]);
    }
}

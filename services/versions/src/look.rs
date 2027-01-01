//! What the window shows: the versions of a file, or what is different in a folder, and what is in one of these.

use std::io::Read;
use std::path::{Path, PathBuf};

use byo_kit::diff::{self, Diff};
use byo_kit::tr;

use crate::copies;
use crate::repo::{Repo, Version};
use crate::state::{Change, State};
use crate::tools::{Run, Trouble};

/// How many versions are shown
pub const MOST: usize = 500;

/// Nobody reads more than that, and comparing it takes long.
const COMPARED: usize = 2 << 20;

/// How much of a file on the disk is read
const LARGEST: u64 = 64 << 20;

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// The file as it is now, which isn't in any commit
    Current,
    Version(Version),
    Change(Change),
}

/// A file or folder in a repository
#[derive(Debug, Clone, PartialEq)]
pub struct Loaded {
    /// Without links in it
    pub path: PathBuf,
    pub repo: Repo,
    /// From the top of the repository
    pub inside: PathBuf,
    pub is_folder: bool,
    /// The file is on the disk.
    pub is_there: bool,
    pub items: Vec<Item>,
    /// There are more versions than those.
    pub has_more: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Preview {
    /// A file that has it, with something that is different if that changes
    File(PathBuf, String),
    /// It was deleted.
    Gone,
    Folder,
    Trouble(Trouble),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    pub preview: Preview,
    /// `None` if it can't be compared
    pub diff: Option<Diff>,
}

/// The same file or folder, without links on the way there
fn real(path: &Path) -> PathBuf {
    let up = || Some(path.parent()?.canonicalize().ok()?.join(path.file_name()?));
    let found = path.canonicalize().ok();
    // Files that were deleted have versions, too.
    found.or_else(up).unwrap_or_else(|| path.to_owned())
}

fn read_file(path: &Path) -> Option<Vec<u8>> {
    let info = std::fs::metadata(path).ok()?;
    if !info.is_file() || info.len() > LARGEST {
        return None;
    }
    let mut data = Vec::new();
    let file = std::fs::File::open(path).ok()?;
    file.take(LARGEST).read_to_end(&mut data).ok()?;
    Some(data)
}

fn is_same(path: &Path, content: &[u8]) -> bool {
    let has_size = std::fs::metadata(path).is_ok_and(|m| m.len() == content.len() as u64);
    has_size && read_file(path).as_deref() == Some(content)
}

pub fn load(run: &dyn Run, path: &Path) -> Result<Loaded, Trouble> {
    let path = real(path);
    let is_folder = path.is_dir();
    let folder = match is_folder {
        true => &*path,
        false => path.parent().ok_or(Trouble::Nowhere)?,
    };
    let repo = Repo::find(folder).ok_or(Trouble::Nowhere)?;
    let inside = path.strip_prefix(&repo.root).unwrap_or(Path::new(""));
    let mut loaded = Loaded {
        inside: inside.to_owned(),
        is_there: path.exists(),
        path,
        repo,
        is_folder,
        items: Vec::new(),
        has_more: false,
    };
    match is_folder {
        true => load_folder(run, &mut loaded)?,
        false => load_file(run, &mut loaded)?,
    }
    Ok(loaded)
}

fn load_folder(run: &dyn Run, to: &mut Loaded) -> Result<(), Trouble> {
    let status = to.repo.status(run)?;
    let mut all = status.inside(&to.inside);
    all.sort_by(|a, b| a.path.cmp(&b.path));
    to.items = all.into_iter().map(Item::Change).collect();
    Ok(())
}

fn load_file(run: &dyn Run, to: &mut Loaded) -> Result<(), Trouble> {
    to.repo.open(run)?;
    let mut all = to.repo.history(run, &to.inside, MOST + 1)?;
    to.has_more = all.len() > MOST;
    all.truncate(MOST);
    if let Some(last) = all.first().filter(|_| to.is_there) {
        let is_kept = !last.is_gone
            && content(run, to, last).is_ok_and(|content| is_same(&to.path, &content));
        if !is_kept {
            to.items.push(Item::Current);
        }
    }
    to.items.extend(all.into_iter().map(Item::Version));
    Ok(())
}

/// What was in the file with one of the versions
pub fn content(run: &dyn Run, of: &Loaded, version: &Version) -> Result<Vec<u8>, Trouble> {
    of.repo.read(run, Some(&version.id), &version.path)
}

fn compare(old: Option<Vec<u8>>, new: Option<Vec<u8>>) -> Option<Diff> {
    let text = |data: Option<Vec<u8>>| {
        let data = data.filter(|d| d.len() <= COMPARED && !d.contains(&0))?;
        String::from_utf8(data).ok()
    };
    Some(diff::diff(&text(old)?, &text(new)?))
}

/// `folder` is where copies are put.
pub fn look(run: &dyn Run, of: &Loaded, index: usize, folder: &Path) -> Look {
    match of.items.get(index) {
        Some(Item::Current) => {
            let last = match of.items.get(index + 1) {
                Some(Item::Version(last)) if !last.is_gone => content(run, of, last).ok(),
                _ => Some(Vec::new()),
            };
            Look {
                preview: on_disk(&of.path),
                diff: compare(last, read_file(&of.path)),
            }
        }
        Some(Item::Version(version)) => look_at_version(run, of, index, version, folder),
        Some(Item::Change(change)) => look_at_change(run, of, change, folder),
        None => Look {
            preview: Preview::Gone,
            diff: None,
        },
    }
}

fn on_disk(path: &Path) -> Preview {
    let Ok(info) = std::fs::metadata(path) else {
        return Preview::Gone;
    };
    if info.is_dir() {
        return Preview::Folder;
    }
    let time = info.modified().ok();
    let time = time.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    let time = time.map_or(0, |t| t.as_millis());
    Preview::File(path.to_owned(), format!("{time}-{}", info.len()))
}

fn copy(folder: &Path, about: &str, name: &Path, content: &[u8]) -> Preview {
    match copies::keep(folder, about, name, content) {
        Ok(path) => Preview::File(path, String::new()),
        Err(e) => Preview::Trouble(Trouble::Other(e.to_string())),
    }
}

fn look_at_version(
    run: &dyn Run,
    of: &Loaded,
    index: usize,
    version: &Version,
    folder: &Path,
) -> Look {
    let before = match of.items.get(index + 1) {
        Some(Item::Version(before)) if !before.is_gone => content(run, of, before).ok(),
        // It began with this one, or what was before isn't in the list.
        _ => (!of.has_more || index + 1 < of.items.len()).then(Vec::new),
    };
    if version.is_gone {
        return Look {
            preview: Preview::Gone,
            diff: compare(before, Some(Vec::new())),
        };
    }
    match content(run, of, version) {
        Ok(content) => {
            let about = format!(
                "{} {} {}",
                of.repo.root.display(),
                version.id,
                version.path.display()
            );
            Look {
                preview: copy(folder, &about, &version.path, &content),
                diff: compare(before, Some(content)),
            }
        }
        Err(trouble) => Look {
            preview: Preview::Trouble(trouble),
            diff: None,
        },
    }
}

fn look_at_change(run: &dyn Run, of: &Loaded, change: &Change, folder: &Path) -> Look {
    let is_new = matches!(change.state, State::Added | State::Untracked);
    let before = change.from.as_ref().unwrap_or(&change.path);
    let old = match is_new {
        true => Ok(Vec::new()),
        false => of.repo.read(run, None, before),
    };
    let path = of.repo.root.join(&change.path);
    if change.state == State::Deleted {
        let preview = match &old {
            Ok(content) => {
                let about = format!("{} last {}", of.repo.root.display(), before.display());
                copy(folder, &about, before, content)
            }
            Err(trouble) => Preview::Trouble(trouble.clone()),
        };
        return Look {
            preview,
            diff: compare(old.ok(), Some(Vec::new())),
        };
    }
    Look {
        preview: on_disk(&path),
        diff: compare(old.ok(), read_file(&path)),
    }
}

/// Have a file be as it was with one of its versions. An error is what to tell people.
pub fn restore(run: &dyn Run, of: &Loaded, version: &Version) -> Result<(), String> {
    // People were told that the current one stays in the history, or that there is none.
    let is_other = match of.items.first() {
        _ if !of.is_there => of.path.exists(),
        Some(Item::Version(last)) if !last.is_gone => {
            let kept = content(run, of, last).map_err(|t| t.text())?;
            !is_same(&of.path, &kept)
        }
        _ => false,
    };
    if is_other {
        return Err(tr!("The file has changed in the meantime. Try again.").to_owned());
    }
    let content = content(run, of, version).map_err(|t| t.text())?;
    copies::replace(&of.path, &content).map_err(|e| describe(&e))
}

/// The same, as another file next to it
pub fn restore_copy(
    run: &dyn Run,
    of: &Loaded,
    version: &Version,
    day: &str,
) -> Result<PathBuf, String> {
    let content = content(run, of, version).map_err(|t| t.text())?;
    copies::put_next_to(&of.path, day, &content).map_err(|e| describe(&e))
}

fn describe(error: &std::io::Error) -> String {
    use std::io::ErrorKind;
    match error.kind() {
        ErrorKind::PermissionDenied => tr!("You don’t have permission to change this folder."),
        ErrorKind::ReadOnlyFilesystem => tr!("This disk is read-only."),
        ErrorKind::StorageFull => tr!("There isn’t enough space on the disk."),
        ErrorKind::NotFound => tr!("The folder doesn’t exist anymore."),
        _ => return tr!("The file can’t be saved: {error}", error),
    }
    .to_owned()
}

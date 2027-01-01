//! Undoing what someone has deleted or trimmed. The whole recordings are in the trash until then, where Files
//! finds them as well, also after this app has ended.

use std::io;
use std::path::{Path, PathBuf};

use byo_kit::tr;
use byo_kit::trash;

use crate::wave::Selection;
use crate::{App, library};

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Deleted {
        path: PathBuf,
        /// Where it is in the trash
        trashed: PathBuf,
        /// What was chosen of it, if someone was about to trim it
        part: Option<Selection>,
    },
    Trimmed {
        path: PathBuf,
        /// Where the whole one is in the trash
        whole: PathBuf,
        part: Selection,
    },
}

/// The last one is the next to be undone, or done again.
#[derive(Default)]
pub struct History {
    pub undo: Vec<Step>,
    pub redo: Vec<Step>,
}

impl Step {
    fn path(&mut self) -> &mut PathBuf {
        match self {
            Self::Deleted { path, .. } | Self::Trimmed { path, .. } => path,
        }
    }
}

impl History {
    /// Something new was done, so what was undone before that is over.
    pub fn done(&mut self, step: Step) {
        self.undo.push(step);
        self.redo.clear();
    }

    pub fn label(&self, name: &str) -> &'static str {
        match (name, self.undo.last(), self.redo.last()) {
            ("undo", Some(Step::Deleted { .. }), _) => tr!("Undo Move to Trash"),
            ("undo", Some(Step::Trimmed { .. }), _) => tr!("Undo Trim"),
            ("undo", None, _) => tr!("Undo"),
            (_, _, Some(Step::Deleted { .. })) => tr!("Redo Move to Trash"),
            (_, _, Some(Step::Trimmed { .. })) => tr!("Redo Trim"),
            _ => tr!("Redo"),
        }
    }

    /// A recording is somewhere else now.
    pub fn moved(&mut self, from: &Path, to: &Path) {
        let steps = self.undo.iter_mut().chain(&mut self.redo);
        for path in steps.map(Step::path).filter(|p| *p == from) {
            to.clone_into(path);
        }
    }
}

/// Put a copy of a recording into the trash, and return where that is.
pub fn keep(path: &Path) -> io::Result<PathBuf> {
    let title = path.file_stem().unwrap_or_default().to_string_lossy();
    let folder = path.parent().unwrap_or(Path::new("/"));
    let copy = library::free(folder, &format!("{title}.whole"), None);
    let date = std::fs::metadata(path)?.modified()?;
    let put = || {
        std::fs::copy(path, &copy)?;
        set_date(&copy, date)?;
        trash::put(&copy)
    };
    put().inspect_err(|_| {
        let _ = std::fs::remove_file(&copy);
    })
}

fn set_date(path: &Path, date: std::time::SystemTime) -> io::Result<()> {
    let file = std::fs::File::options().write(true).open(path)?;
    file.set_modified(date)
}

/// Why something can't be put back, for people
fn why(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::NotFound => tr!("It’s no longer in the trash.").to_owned(),
        _ => e.to_string(),
    }
}

impl App {
    pub fn can_undo(&self, name: &str) -> bool {
        let steps = match name {
            "undo" => &self.history.undo,
            _ => &self.history.redo,
        };
        !steps.is_empty() && self.live.is_none() && !self.is_cutting
    }

    pub fn undo(&mut self) {
        let Some(step) = self.history.undo.pop() else {
            return;
        };
        let (from, wanted, part) = match &step {
            Step::Deleted {
                path,
                trashed,
                part,
            } => (trashed.clone(), path.clone(), *part),
            Step::Trimmed { path, whole, part } => (whole.clone(), path.clone(), Some(*part)),
        };
        let is_trimmed = matches!(step, Step::Trimmed { .. });
        let mut to = wanted.clone();
        if !is_trimmed && std::fs::symlink_metadata(&to).is_ok() {
            // Another one has its name by now.
            let title = to.file_stem().unwrap_or_default().to_string_lossy();
            let folder = to.parent().unwrap_or(Path::new("/"));
            to = library::free(folder, &title, None);
        }
        if is_trimmed {
            self.say("pause", &[]);
        }
        let take_back = match is_trimmed {
            true => trash::take_back_over,
            false => trash::take_back,
        };
        let folder = to.parent().map_or(Ok(()), std::fs::create_dir_all);
        if let Err(e) = folder.and_then(|()| take_back(&from, &to)) {
            let title = to.file_stem().unwrap_or_default().to_string_lossy();
            self.problem = tr!(
                "Couldn’t restore “{name}”. {error}",
                name = title,
                error = why(&e)
            );
            return;
        }
        self.problem.clear();
        self.history.redo.push(step);
        self.history.moved(&wanted, &to);
        self.reload();
        self.chosen = Some(to);
        self.load();
        self.selection = part.filter(|_| self.current().is_some());
    }

    pub fn redo(&mut self) {
        let Some(step) = self.history.redo.pop() else {
            return;
        };
        match step {
            Step::Deleted { path, part, .. } => {
                self.choose(Some(path));
                self.selection = part;
                self.put_away(true);
            }
            Step::Trimmed { path, part, .. } => {
                self.choose(Some(path.clone()));
                self.trim(path, part, true);
            }
        }
    }
}

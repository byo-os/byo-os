//! What is different from the last commit, and how that looks for a folder.

use byo_kit::{tr, trc};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The order says which one counts for something with several in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    /// Something in this folder is different.
    Changed,
    Untracked,
    Renamed,
    Deleted,
    Added,
    Modified,
    /// Two versions of it don't fit together, and someone has to decide.
    Conflict,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            Self::Changed => "changed",
            Self::Untracked => "untracked",
            Self::Renamed => "renamed",
            Self::Deleted => "deleted",
            Self::Added => "added",
            Self::Modified => "modified",
            Self::Conflict => "conflict",
        }
    }

    /// For people
    pub fn label(self) -> &'static str {
        match self {
            // Translators: The state of a file that differs from the last version
            Self::Changed | Self::Modified => tr!("Modified"),
            Self::Untracked => tr!("Not tracked"),
            // Translators: The state of a file
            Self::Renamed => tr!("Renamed"),
            Self::Deleted => trc!("file", "Deleted"),
            Self::Added => trc!("file", "Added"),
            Self::Conflict => tr!("Conflict"),
        }
    }
}

/// Paths are from the top of the repository.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub path: PathBuf,
    pub state: State,
    /// What it was called before
    pub from: Option<PathBuf>,
}

impl Change {
    pub fn new(path: impl Into<PathBuf>, state: State) -> Self {
        Self {
            path: path.into(),
            state,
            from: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    /// The branch or bookmark, or the start of a commit if there is none
    pub branch: String,
    pub ahead: u32,
    pub behind: u32,
    pub changes: Vec<Change>,
}

impl Status {
    /// The states of what is directly in a folder. `folder` is empty for the top.
    pub fn children(&self, folder: &Path) -> BTreeMap<String, State> {
        let mut all: BTreeMap<String, State> = BTreeMap::new();
        for change in &self.changes {
            let Ok(rest) = change.path.strip_prefix(folder) else {
                continue;
            };
            let mut parts = rest.components();
            let Some(name) = parts.next() else {
                continue;
            };
            let name = name.as_os_str().to_string_lossy().into_owned();
            let state = match (parts.next(), change.state) {
                (None, state) => state,
                (Some(_), State::Conflict) => State::Conflict,
                (Some(_), _) => State::Changed,
            };
            let known = all.entry(name).or_insert(state);
            *known = state.max(*known);
        }
        all
    }

    /// The changes in a folder
    pub fn inside(&self, folder: &Path) -> Vec<Change> {
        let changes = self.changes.iter();
        let inside = changes.filter(|c| c.path.starts_with(folder));
        inside.cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status() -> Status {
        Status {
            changes: vec![
                Change::new("a.txt", State::Modified),
                Change::new("src/b.rs", State::Added),
                Change::new("src/deep/c.rs", State::Conflict),
                Change::new("docs/d.md", State::Deleted),
                Change::new("new", State::Untracked),
            ],
            ..Status::default()
        }
    }

    #[test]
    fn folders_have_what_is_in_them() {
        let children = |folder: &str| {
            let all = status().children(Path::new(folder));
            let all = all.iter().map(|(n, s)| format!("{n}={}", s.name()));
            all.collect::<Vec<_>>().join(" ")
        };
        assert_eq!(
            children(""),
            "a.txt=modified docs=changed new=untracked src=conflict"
        );
        assert_eq!(children("src"), "b.rs=added deep=conflict");
        assert_eq!(children("other"), "");
    }
}

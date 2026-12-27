//! Finds the repository that a file is in, and asks whoever knows about it.

use std::path::{Path, PathBuf};

use crate::state::Status;
use crate::tools::{Run, Tool, Trouble};
use crate::{git, hg, jj};

/// One of the versions of a file
#[derive(Debug, Clone, PartialEq)]
pub struct Version {
    /// The commit
    pub id: String,
    pub author: String,
    /// In seconds since 1970
    pub time: i64,
    /// The first line of what someone wrote about it
    pub title: String,
    /// What it was called then, from the top of the repository
    pub path: PathBuf,
    /// It was deleted with this one.
    pub is_gone: bool,
}

impl Version {
    /// From the four fields that `jj` and `hg` are asked for, with a zero byte after each. A time can have an offset after it.
    pub fn read_all(said: &[u8], file: &Path) -> Vec<Self> {
        let said = String::from_utf8_lossy(said);
        let parts: Vec<&str> = said.split('\0').collect();
        let all = parts.chunks_exact(4).filter_map(|part| {
            let id = part[0].trim();
            let time = part[2].split(' ').next().unwrap_or_default();
            is_id(id).then(|| Self {
                id: id.to_owned(),
                author: part[1].to_owned(),
                time: time.parse().unwrap_or(0),
                title: part[3].to_owned(),
                path: file.to_owned(),
                is_gone: false,
            })
        });
        all.collect()
    }
}

/// Whether it is the whole ID of a commit. Nothing else ever gets to where a program expects one.
pub fn is_id(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// A folder with versions of all that is in it
#[derive(Debug, Clone, PartialEq)]
pub struct Repo {
    pub root: PathBuf,
    pub tool: Tool,
    /// Git can read it as well, if it isn't one of Git itself.
    pub has_git: bool,
}

impl Repo {
    /// The one that a folder is in. Its path has no links in it.
    pub fn find(folder: &Path) -> Option<Self> {
        let is_own = |part: std::path::Component| {
            [".git", ".jj", ".hg"]
                .iter()
                .any(|n| part.as_os_str() == *n)
        };
        // What is in there isn't for people.
        if folder.components().any(is_own) {
            return None;
        }
        folder.ancestors().find_map(Self::at)
    }

    fn at(root: &Path) -> Option<Self> {
        let git = root.join(".git");
        let has_git = git.join("HEAD").exists() || git.is_file();
        let tool = match () {
            () if root.join(".jj/repo").exists() => Tool::Jj,
            () if has_git => Tool::Git,
            () if root.join(".hg/requires").exists() || root.join(".hg/store").exists() => Tool::Hg,
            () => return None,
        };
        Some(Self {
            root: root.to_owned(),
            tool,
            has_git,
        })
    }

    /// Whom to ask about files
    fn reader(&self) -> Tool {
        match self.has_git {
            true => Tool::Git,
            false => self.tool,
        }
    }

    /// Whether it can be read
    pub fn open(&self, run: &dyn Run) -> Result<(), Trouble> {
        match self.reader() {
            Tool::Git => git::open(run, &self.root),
            Tool::Jj | Tool::Hg => Ok(()),
        }
    }

    pub fn status(&self, run: &dyn Run) -> Result<Status, Trouble> {
        self.open(run)?;
        // If all of the home folder is one, only few things in it are meant to be.
        let is_home = self.root == byo_kit::folders::home();
        let mut status = match self.reader() {
            Tool::Git => git::status(run, &self.root, !is_home)?,
            Tool::Jj => jj::status(run, &self.root)?,
            Tool::Hg => hg::status(run, &self.root)?,
        };
        if self.tool == Tool::Jj && self.has_git {
            // It isn't on any branch for Git. Without `jj`, there is only the commit.
            status.branch = jj::bookmark(run, &self.root).unwrap_or(status.branch);
        }
        Ok(status)
    }

    /// `file` is from the top. The last version comes first.
    pub fn history(
        &self,
        run: &dyn Run,
        file: &Path,
        most: usize,
    ) -> Result<Vec<Version>, Trouble> {
        match self.reader() {
            Tool::Git => git::history(run, &self.root, file, most),
            Tool::Jj => jj::history(run, &self.root, file, most),
            Tool::Hg => hg::history(run, &self.root, file, most),
        }
    }

    /// What was in a file with a commit, or with the last one
    pub fn read(&self, run: &dyn Run, id: Option<&str>, file: &Path) -> Result<Vec<u8>, Trouble> {
        if id.is_some_and(|id| !is_id(id)) {
            return Err(Trouble::Other("not a version".into()));
        }
        match self.reader() {
            Tool::Git => git::read(run, &self.root, id, file),
            Tool::Jj => jj::read(run, &self.root, id, file),
            Tool::Hg => hg::read(run, &self.root, id, file),
        }
    }

    pub fn branches(&self, run: &dyn Run) -> Result<Vec<String>, Trouble> {
        match self.tool {
            Tool::Git => git::branches(run, &self.root),
            Tool::Jj => jj::branches(run, &self.root),
            Tool::Hg => hg::branches(run, &self.root),
        }
    }

    /// The folders where something changes with each commit and each other branch
    pub fn watched(&self) -> Vec<PathBuf> {
        let root = &self.root;
        let mut all = vec![
            root.join(".git"),
            root.join(".git/refs/heads"),
            root.join(".jj/repo/op_heads/heads"),
            root.join(".hg"),
        ];
        // A second folder of the same repository only has a file that says where the rest is.
        if let Ok(text) = std::fs::read_to_string(root.join(".git"))
            && let Some(path) = text.strip_prefix("gitdir:")
        {
            all.push(root.join(path.trim()));
        }
        all.retain(|p| p.is_dir());
        all
    }

    pub fn name(&self) -> String {
        let name = self.root.file_name();
        name.map_or("/".into(), |n| n.to_string_lossy().into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_of_versions() {
        let [a, b] = ["a".repeat(40), "b".repeat(40)];
        let said = format!("{a}\0Ana\01700000000 -3600\0First\0\n{b}\0Ben\05\0\0");
        let all = Version::read_all(said.as_bytes(), Path::new("x"));
        let all: Vec<_> = all.iter().map(|v| (&*v.id, v.time, &*v.title)).collect();
        assert_eq!(all, [(&*a, 1_700_000_000, "First"), (&*b, 5, "")]);
    }

    #[test]
    fn only_whole_ids() {
        assert!(is_id(&"0123456789abcdef".repeat(4)));
        for text in ["HEAD", "", "--output=x", "abc", "g".repeat(40).as_str()] {
            assert!(!is_id(text), "{text}");
        }
    }

    #[test]
    fn the_nearest_one() {
        let root = std::env::temp_dir().join(format!("byo-versions-{}-find", std::process::id()));
        let make = |path: &str| std::fs::create_dir_all(root.join(path)).unwrap();
        make("a/.hg/store");
        make("a/b/c");
        make("a/b/.git/objects");
        make("a/j/.jj/repo");
        assert_eq!(Repo::find(&root.join("a/b/c")).unwrap().tool, Tool::Hg);
        std::fs::write(root.join("a/b/.git/HEAD"), "ref: refs/heads/main").unwrap();
        let found = Repo::find(&root.join("a/b/c")).unwrap();
        assert_eq!((found.tool, found.root), (Tool::Git, root.join("a/b")));
        assert_eq!(Repo::find(&root.join("a/b/.git/objects")), None);
        let found = Repo::find(&root.join("a/j")).unwrap();
        assert_eq!((found.tool, found.has_git), (Tool::Jj, false));
        std::fs::remove_dir_all(root).unwrap();
    }
}

//! Which files are looked at. What isn't is neither in the index nor in an answer.

use std::ffi::OsStr;
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ignore::gitignore::{Gitignore, GitignoreBuilder};

use crate::kinds::end_of;
use crate::system;

/// Folders with files that programs have made for themselves
const BORING: [&str; 7] = [
    "node_modules",
    "__pycache__",
    "snap",
    "lost+found",
    "DerivedData",
    "bower_components",
    "CMakeFiles",
];

/// These are boring next to something that says that there is a project. Otherwise, they could be anything, such as the
/// `build` of a house.
const BUILT: [&str; 6] = ["target", "build", "dist", "vendor", "out", "_build"];
const PROJECTS: [&str; 16] = [
    ".git",
    ".hg",
    ".jj",
    "Cargo.toml",
    "package.json",
    "CMakeLists.txt",
    "Makefile",
    "meson.build",
    "go.mod",
    "composer.json",
    "pyproject.toml",
    "setup.py",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "mix.exs",
];

/// A folder with one of these isn't looked into.
const SIGNS: [&str; 2] = [".nomedia", ".noindex"];
const CACHE: &str = "CACHEDIR.TAG";
/// What has to be at the start of that, so that nobody hides something by accident
const CACHE_SIGN: &[u8] = b"Signature: 8a477f597d28d172789f06886806bc55";

/// The names of files that change what is known about the others in their folder
pub fn is_sign(name: &OsStr) -> bool {
    name == ".gitignore" || name == CACHE || SIGNS.iter().any(|s| name == *s)
}

/// Not even the names of these
pub fn is_hidden(name: &OsStr) -> bool {
    let name = name.as_encoded_bytes();
    name.starts_with(b".") || name.ends_with(b"~")
}

/// Whether a folder isn't looked into because of its name. Its own name is still known.
pub fn is_boring(name: &str, has_project: bool) -> bool {
    BORING.contains(&name)
        || has_project && BUILT.contains(&name)
        || matches!(
            end_of(name).as_deref(),
            Some("photoslibrary" | "xcodeproj" | "app" | "framework" | "sparsebundle" | "lrdata")
        )
}

pub fn is_project(name: &OsStr) -> bool {
    PROJECTS.iter().any(|p| name == *p)
}

/// What is in these is never read, whatever the settings say: passwords and keys, and what apps have better words for.
pub fn is_secret(name: &str) -> bool {
    let is_known = matches!(
        end_of(name).as_deref(),
        Some(
            "kdbx"
                | "kdb"
                | "keychain"
                | "keyring"
                | "gpg"
                | "pgp"
                | "asc"
                | "pem"
                | "p12"
                | "pfx"
                | "ppk"
                | "jks"
                | "keystore"
                | "ovpn"
                | "age"
                | "agekey"
                | "env"
                | "vcf"
                | "ics"
                | "eml"
                | "mbox"
        )
    );
    is_known || name.starts_with("id_") && !name.contains('.')
}

/// Whether a folder says that it shouldn't be looked into
pub fn is_closed(folder: &Path, names: &[&OsStr]) -> bool {
    if names.iter().any(|n| SIGNS.iter().any(|s| *n == *s)) {
        return true;
    }
    if !names.iter().any(|n| *n == CACHE) {
        return false;
    }
    let mut start = [0; CACHE_SIGN.len()];
    let file = system::open(&folder.join(CACHE));
    file.is_ok_and(|mut f| f.read_exact(&mut start).is_ok() && start == CACHE_SIGN)
}

/// What people have excluded
#[derive(Debug, Clone, Default, PartialEq, Hash)]
pub struct Excluded(Vec<PathBuf>);

impl Excluded {
    /// One path per line, which can begin with `~`
    pub fn parse(list: &str, home: &Path) -> Self {
        let path = |line: &str| {
            let path = match line.strip_prefix('~') {
                Some(rest) => home.join(rest.trim_start_matches('/')),
                None => PathBuf::from(line),
            };
            path.is_absolute().then_some(path)
        };
        let lines = list.lines().map(str::trim).filter(|l| !l.is_empty());
        Self(lines.filter_map(path).take(1000).collect())
    }

    pub fn has(&self, path: &Path) -> bool {
        self.0.iter().any(|e| path.starts_with(e))
    }

    /// Whether everything that this one excludes was excluded before
    pub fn is_only_less(&self, before: &Self) -> bool {
        self.0.iter().all(|e| before.has(e))
    }
}

/// What the `.gitignore` files above something say. Only its name is known then.
#[derive(Debug, Clone, Default)]
pub struct Ignored(Option<Arc<Level>>);

#[derive(Debug)]
struct Level {
    rules: Gitignore,
    above: Ignored,
}

impl Ignored {
    /// With what a folder says itself
    pub fn enter(&self, folder: &Path) -> Self {
        let Some(rules) = read(folder) else {
            return self.clone();
        };
        // What is above a repository isn't part of it.
        let above = match folder.join(".git").exists() {
            true => Self::default(),
            false => self.clone(),
        };
        Self(Some(Arc::new(Level { rules, above })))
    }

    /// For a folder that was reached in another way than from the root
    pub fn above(root: &Path, folder: &Path) -> Self {
        let mut all: Vec<&Path> = folder
            .ancestors()
            .take_while(|a| a.starts_with(root))
            .collect();
        all.reverse();
        all.into_iter().fold(Self::default(), |i, f| i.enter(f))
    }

    pub fn has(&self, path: &Path, is_folder: bool) -> bool {
        let mut next = self;
        while let Some(level) = &next.0 {
            let found = level.rules.matched(path, is_folder);
            if !found.is_none() {
                return found.is_ignore();
            }
            next = &level.above;
        }
        false
    }
}

fn read(folder: &Path) -> Option<Gitignore> {
    const LARGEST: u64 = 256 * 1024;
    let path = folder.join(".gitignore");
    // Most folders have none.
    fs::symlink_metadata(&path).ok()?;
    let mut text = Vec::new();
    system::open(&path)
        .ok()?
        .take(LARGEST)
        .read_to_end(&mut text)
        .ok()?;
    let mut builder = GitignoreBuilder::new(folder);
    for line in String::from_utf8_lossy(&text).lines().take(5000) {
        // One with a mistake doesn't count, as with Git.
        let _ = builder.add_line(None, line);
    }
    builder.build().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert!(is_hidden(OsStr::new(".ssh")) && is_hidden(OsStr::new("a~")));
        assert!(!is_hidden(OsStr::new("a.txt")));
        assert!(is_boring("node_modules", false) && is_boring("build", true));
        assert!(!is_boring("build", false) && is_boring("My.photoslibrary", false));
        for name in ["a.kdbx", "A.KDBX", "id_ed25519", "server.pem", "me.vcf"] {
            assert!(is_secret(name), "{name}");
        }
        assert!(!is_secret("ideas.txt") && !is_secret("id_card.txt"));
    }

    #[test]
    fn excluded_folders() {
        let all = Excluded::parse("~/Private\n/mnt/x\nrelative\n\n", Path::new("/home/ana"));
        assert!(all.has(Path::new("/home/ana/Private/a")) && all.has(Path::new("/mnt/x")));
        assert!(!all.has(Path::new("/home/ana/Private2")));
        let less = Excluded::parse("/mnt/x/y", Path::new("/"));
        assert!(less.is_only_less(&all) && !all.is_only_less(&less));
    }

    #[test]
    fn what_folders_say() {
        let root = std::env::temp_dir().join(format!("byo-search-rules-{}", std::process::id()));
        fs::create_dir_all(root.join("a/b")).unwrap();
        fs::write(root.join(".gitignore"), "*.log\nlocal/\n").unwrap();
        fs::write(root.join("a/.gitignore"), "!keep.log\n").unwrap();
        let ignored = Ignored::above(&root, &root.join("a/b"));
        assert!(ignored.has(&root.join("a/b/x.log"), false));
        assert!(!ignored.has(&root.join("a/b/keep.log"), false));
        assert!(ignored.has(&root.join("a/local"), true));
        assert!(!ignored.has(&root.join("a/local"), false));
        assert!(!Ignored::above(&root, &root).has(&root.join("a.txt"), false));

        fs::write(root.join("a").join(CACHE), "something").unwrap();
        assert!(!is_closed(&root.join("a"), &[OsStr::new(CACHE)]));
        fs::write(root.join("a").join(CACHE), CACHE_SIGN).unwrap();
        assert!(is_closed(&root.join("a"), &[OsStr::new(CACHE)]));
        assert!(is_closed(&root, &[OsStr::new(".nomedia")]));
        fs::remove_dir_all(root).unwrap();
    }
}

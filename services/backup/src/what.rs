//! What is in a backup, and what isn't: the home folder, without what can be made or downloaded again.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use crate::engine::{self, Stop};

/// A kind of files that is left out
#[derive(Debug, PartialEq)]
pub struct Rule {
    pub id: &'static str,
    pub name: &'static str,
    /// People can have it in the backup, too.
    pub is_choice: bool,
    /// Paths in the home folder, where `*` is a part of any name. With `**/` at the start, they can be anywhere in it.
    patterns: &'static [&'static str],
    /// Folders that say about themselves that they can be made again
    has_tag: bool,
}

const fn rule(
    id: &'static str,
    name: &'static str,
    is_choice: bool,
    patterns: &'static [&'static str],
) -> Rule {
    Rule {
        id,
        name,
        is_choice,
        patterns,
        has_tag: false,
    }
}

pub static RULES: [Rule; 7] = [
    rule(
        "caches",
        "Caches",
        false,
        &[
            ".cache",
            "Library/Caches",
            "**/Cache",
            "**/Code Cache",
            "**/GPUCache",
            ".var/app/*/cache",
            "snap/*/*/.cache",
            // Files that are just being restored
            "**/.byo-restore-*",
        ],
    ),
    rule("trash", "Trash", false, &[".local/share/Trash", ".Trash"]),
    Rule {
        has_tag: true,
        ..rule(
            "development",
            "Build Files and Packages",
            false,
            &["**/node_modules", "**/.venv", "**/__pycache__"],
        )
    },
    rule(
        "components",
        "Downloaded Components",
        false,
        &[".local/share/byo"],
    ),
    rule(
        "games",
        "Games From Steam",
        true,
        &[
            ".local/share/Steam/steamapps",
            ".var/app/com.valvesoftware.Steam/.local/share/Steam/steamapps",
            "Library/Application Support/Steam/steamapps",
        ],
    ),
    rule(
        "containers",
        "Containers",
        true,
        &[
            ".local/share/containers",
            ".local/share/docker",
            "Library/Containers/com.docker.docker/Data/vms",
            "Library/Application Support/com.apple.container",
        ],
    ),
    rule(
        "machines",
        "Virtual Machines",
        true,
        &[
            ".local/share/byo-os/machines",
            ".local/share/gnome-boxes",
            ".local/share/libvirt/images",
            "VirtualBox VMs",
            "Parallels",
            "Library/Containers/com.utmapp.UTM/Data/Documents",
            "**/*.qcow2",
            "**/*.vdi",
            "**/*.vmdk",
            "**/*.vhdx",
        ],
    ),
];

/// What someone has decided, and where everything is
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Choice {
    pub home: PathBuf,
    /// The IDs of rules that don't count
    pub include: BTreeSet<String>,
    /// More that is left out
    pub exclude: Vec<PathBuf>,
    /// Backups themselves and what belongs to them, which must never be in one
    pub own: Vec<PathBuf>,
}

/// What a pattern of restic can't be told as it is. It also knows variables, with `$`.
fn literal(path: &Path) -> Option<String> {
    let text = path.to_str().filter(|t| !t.contains(['\n', '\r']))?;
    Some(engine::escape(text).replace('$', "$$"))
}

/// Whether a name fits one with at most a few `*`
fn fits(pattern: &str, name: &[u8]) -> bool {
    let mut parts = pattern.split('*').map(str::as_bytes);
    let Some(mut rest) = parts.next().and_then(|first| name.strip_prefix(first)) else {
        return false;
    };
    let mut parts: Vec<_> = parts.collect();
    let Some(last) = parts.pop() else {
        return rest.is_empty();
    };
    for part in parts {
        let found = rest
            .windows(part.len().max(1))
            .position(|w| w.starts_with(part));
        let Some(at) = found else {
            return false;
        };
        rest = &rest[at + part.len()..];
    }
    rest.len() >= last.len() && rest.ends_with(last)
}

impl Rule {
    /// Whether something in the home folder is left out by it. What is around it isn't.
    fn is_about(&self, inside: &Path) -> bool {
        self.patterns.iter().any(|pattern| {
            if let Some(name) = pattern.strip_prefix("**/") {
                return inside.file_name().is_some_and(|n| fits(name, n.as_bytes()));
            }
            let mut names = inside.iter();
            let all = pattern
                .split('/')
                .all(|p| names.next().is_some_and(|n| fits(p, n.as_bytes())));
            all && names.next().is_none()
        })
    }
}

impl Choice {
    fn rules(&self) -> impl Iterator<Item = &'static Rule> {
        let is_on = |r: &&Rule| !(r.is_choice && self.include.contains(r.id));
        RULES.iter().filter(is_on)
    }

    /// All that is left out, for restic
    pub fn patterns(&self) -> Vec<String> {
        let home = literal(&self.home).unwrap_or_default();
        let home = home.trim_end_matches('/');
        let of_rules = self.rules().flat_map(|r| r.patterns);
        let mut all: Vec<String> = of_rules.map(|p| format!("{home}/{p}")).collect();
        let paths = self.own.iter().chain(&self.exclude);
        all.extend(paths.filter(|p| p.is_absolute()).filter_map(|p| literal(p)));
        all
    }

    /// Why something isn't in a backup: the ID of the rule, or `own` for what people have chosen
    fn why(&self, path: &Path, is_folder: bool) -> Option<&'static str> {
        if self.own.iter().any(|p| p == path) {
            return Some("");
        }
        if self.exclude.iter().any(|p| p == path) {
            return Some("own");
        }
        let inside = path.strip_prefix(&self.home).ok()?;
        let rule = RULES
            .iter()
            .find(|r| r.is_about(inside) || (is_folder && r.has_tag && is_tagged(path)))?;
        Some(rule.id)
    }
}

/// See bford.info/cachedir. restic looks for it as well.
fn is_tagged(folder: &Path) -> bool {
    use std::io::Read as _;
    const START: &[u8] = b"Signature: 8a477f597d28d172789f06886806bc55";
    let mut start = [0; START.len()];
    let file = fs::File::open(folder.join("CACHEDIR.TAG"));
    file.is_ok_and(|mut f| f.read_exact(&mut start).is_ok() && start == *START)
}

/// How much one of the rules is about
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Size {
    pub id: String,
    pub files: u64,
    pub bytes: u64,
}

/// Folders can't be deeper than that.
const DEEPEST: usize = 256;

/// Look through all files for how much is in the backup, and how much isn't. This can take minutes.
pub fn measure(choice: &Choice, stop: &Stop) -> Option<(Size, Vec<Size>)> {
    let mut all: Vec<Size> = RULES
        .iter()
        .map(|r| r.id)
        .chain(["own"])
        .map(|id| Size {
            id: id.to_owned(),
            ..Size::default()
        })
        .collect();
    let mut inside = Size::default();
    let disk = fs::metadata(&choice.home).ok()?.dev();
    let mut folders = vec![(choice.home.clone(), None::<&'static str>, 0)];
    while let Some((folder, why, depth)) = folders.pop() {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            let Ok(about) = entry.metadata() else {
                continue;
            };
            let path = entry.path();
            let why = why.or_else(|| choice.why(&path, about.is_dir()));
            if about.is_dir() {
                if about.dev() == disk && depth < DEEPEST && why != Some("") {
                    folders.push((path, why, depth + 1));
                }
                continue;
            }
            let to = match why {
                None => Some(&mut inside),
                Some(id) => all.iter_mut().find(|s| s.id == id),
            };
            if let Some(to) = to {
                to.files += 1;
                // Holes in a file take no space.
                to.bytes += about.len().min(about.blocks() * 512);
            }
        }
    }
    all.retain(|s| s.files > 0);
    all.sort_by_key(|s| std::cmp::Reverse(s.bytes));
    Some((inside, all))
}

/// The steps of the first backup, so that what matters most is safe first, and a break doesn't lose much. The last one is
/// everything, as each later backup is.
pub fn stages(
    home: &Path,
    special: &[(PathBuf, &'static str)],
    more: &[PathBuf],
) -> Vec<Vec<PathBuf>> {
    let of = |roles: &[&str]| -> Vec<PathBuf> {
        let all = special
            .iter()
            .filter(|(p, role)| roles.contains(role) && p.is_dir());
        all.map(|(p, _)| p.clone()).collect()
    };
    let mut stages: Vec<Vec<PathBuf>> = Vec::new();
    for roles in [
        &["documents", "desktop"][..],
        &["documents", "desktop", "pictures"],
    ] {
        let paths = of(roles);
        if !paths.is_empty() && stages.last() != Some(&paths) {
            stages.push(paths);
        }
    }
    let mut all = vec![home.to_owned()];
    all.extend(apart(home));
    let special = special.iter().map(|(p, _)| p);
    // Someone may have the pictures on another disk.
    for path in special.chain(more) {
        let is_there = path.is_absolute() && path.is_dir();
        if is_there && !path.starts_with(home) && !all.contains(path) {
            all.push(path.clone());
        }
    }
    stages.push(all);
    stages
}

/// Parts of a Btrfs disk look like other disks, but belong to the home folder. Real ones are mounted, and stay out.
fn apart(home: &Path) -> Vec<PathBuf> {
    // Apple volumes cannot contain Btrfs subvolumes. Probing unrelated
    // folders here can block on a macOS privacy prompt before backup starts.
    if cfg!(target_vendor = "apple") {
        return Vec::new();
    }
    let mounts = fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    let is_mounted = |path: &Path| {
        let path = path.to_string_lossy().replace(' ', "\\040");
        mounts.lines().any(|l| l.split(' ').nth(4) == Some(&path))
    };
    let Ok(disk) = fs::metadata(home).map(|m| m.dev()) else {
        return Vec::new();
    };
    let folders = |of: &Path| -> Vec<PathBuf> {
        let all = fs::read_dir(of).into_iter().flatten().flatten();
        let all = all.filter(|e| e.file_type().is_ok_and(|t| t.is_dir()));
        all.map(|e| e.path()).take(1000).collect()
    };
    let is_apart = |p: &PathBuf| {
        let is_other = fs::metadata(p).is_ok_and(|m| m.dev() != disk && m.ino() == 256);
        is_other && !is_mounted(p) && p.file_name() != Some(OsStr::new(".snapshots"))
    };
    let first = folders(home);
    let second: Vec<_> = first.iter().flat_map(|f| folders(f)).collect();
    first.into_iter().chain(second).filter(is_apart).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    fn choice(home: &Path) -> Choice {
        Choice {
            home: home.to_owned(),
            exclude: vec![home.join("big")],
            own: vec![home.join("store")],
            ..Choice::default()
        }
    }

    #[test]
    fn names() {
        for (pattern, name, is) in [
            ("a", "a", true),
            ("a", "ab", false),
            ("*", "ab", true),
            ("*.vdi", "a.vdi", true),
            ("*.vdi", "vdi", false),
            ("a*b", "ab", true),
            ("a*b", "a", false),
            ("a*b*c", "a1b2c", true),
            ("a*b*c", "a1c2b", false),
        ] {
            assert_eq!(fits(pattern, name.as_bytes()), is, "{pattern} {name}");
        }
    }

    #[test]
    fn what_is_left_out() {
        let mut choice = choice(Path::new("/home/ana"));
        let why = |choice: &Choice, path: &str| choice.why(&choice.home.join(path), false);
        assert_eq!(why(&choice, ".cache"), Some("caches"));
        assert_eq!(why(&choice, "a/.cache"), None);
        assert_eq!(why(&choice, ".config/App/Code Cache"), Some("caches"));
        assert_eq!(why(&choice, ".var/app/org.a/cache"), Some("caches"));
        assert_eq!(why(&choice, "a/b/node_modules"), Some("development"));
        assert_eq!(why(&choice, "a/disk.qcow2"), Some("machines"));
        assert_eq!(why(&choice, "Documents"), None);
        assert_eq!(why(&choice, "big"), Some("own"));
        let has = |c: &Choice, end: &str| c.patterns().iter().any(|p| p.ends_with(end));
        assert!(has(&choice, "/home/ana/**/*.vdi") && has(&choice, "/home/ana/store"));
        choice.include = ["machines".to_owned(), "caches".to_owned()].into();
        assert!(!has(&choice, "*.vdi"));
        // That is no choice.
        assert!(has(&choice, "/.cache"));
    }

    #[test]
    fn odd_paths() {
        let mut choice = choice(Path::new("/home/a[$b"));
        choice.exclude = vec!["/x/a*".into(), "/x/a\nb".into(), "relative".into()];
        let all = choice.patterns();
        assert!(all.contains(&r"/home/a\[$$b/.cache".to_owned()));
        assert!(all.contains(&r"/x/a\*".to_owned()));
        assert!(!all.iter().any(|p| p.contains('\n') || p == "relative"));
    }

    #[test]
    fn sizes() {
        let folder = Folder::new("sizes");
        let home = folder.path();
        let write = |path: &str, count: usize| {
            let path = home.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, vec![1; count]).unwrap();
        };
        write("Documents/a", 10_000);
        write(".cache/a/b", 20_000);
        write("p/target/x", 5);
        write("big/a", 5);
        write("store/a", 5);
        let tag = "Signature: 8a477f597d28d172789f06886806bc55\n";
        fs::write(home.join("p/target/CACHEDIR.TAG"), tag).unwrap();
        let (inside, all) = measure(&choice(home), &engine::unstoppable()).unwrap();
        assert_eq!(inside.files, 1);
        let mut files: Vec<_> = all.iter().map(|s| (&*s.id, s.files)).collect();
        files.sort_unstable();
        assert_eq!(files, [("caches", 1), ("development", 2), ("own", 1)]);
        let stop = engine::unstoppable();
        stop.store(true, Ordering::Relaxed);
        assert_eq!(measure(&choice(home), &stop), None);
    }

    #[test]
    fn steps() {
        let folder = Folder::new("steps");
        let home = folder.path().join("home");
        for name in ["home/Documents", "home/Pictures", "Music", "more"] {
            fs::create_dir_all(folder.path().join(name)).unwrap();
        }
        let special = [
            (home.join("Documents"), "documents"),
            (home.join("Desktop"), "desktop"),
            (home.join("Pictures"), "pictures"),
            (folder.path().join("Music"), "music"),
        ];
        let more = [folder.path().join("more"), folder.path().join("gone")];
        let all = stages(&home, &special, &more);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0], [home.join("Documents")]);
        assert_eq!(
            all[2],
            [
                home.clone(),
                folder.path().join("Music"),
                folder.path().join("more")
            ]
        );
        assert_eq!(stages(&home, &[], &[]), [vec![home]]);
    }
}

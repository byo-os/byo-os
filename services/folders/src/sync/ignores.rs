//! What isn't synchronized, as it would be damaged by it: repositories and databases are many files that belong together, and
//! Syncthing copies one after the other. Each device works that out for itself.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use byo_transfer::outside::HIDDEN;

/// Folders with more files than that get slow.
pub const MANY: u64 = 200_000;
/// We stop counting here.
const MOST: u64 = 1_000_000;
const DEEPEST: usize = 64;

/// What was found in a folder
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    /// The lines of its list of what to ignore
    pub patterns: Vec<String>,
    /// Folders that are left out, for people
    pub repositories: Vec<String>,
    pub files: u64,
    /// Files that were changed in two places at once, so that there are several versions now
    pub conflicts: Vec<String>,
}

const REPOSITORIES: [&str; 3] = [".git", ".jj", ".hg"];
/// Things that look like one file on a Mac, but are full of databases, and disks of virtual machines
const PACKAGES: [&str; 5] = [
    "*.photoslibrary",
    "*.musiclibrary",
    "*.utm",
    "*.vmwarevm",
    "*.pvm",
];

/// A path as a pattern that only fits itself
fn pattern(path: &str) -> String {
    let mut out = String::from("/");
    for c in path.chars() {
        if matches!(c, '*' | '?' | '[' | ']' | '{' | '}' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The name of a copy that Syncthing has made, such as `plan.sync-conflict-20261229-101112-ABCDEFG.txt`
pub fn is_conflict(name: &str) -> bool {
    name.split_once(".sync-conflict-").is_some_and(|(_, rest)| {
        let mut parts = rest.splitn(3, '-');
        let is_number = |p: Option<&str>, length: usize| {
            p.is_some_and(|p| p.len() == length && p.bytes().all(|b| b.is_ascii_digit()))
        };
        is_number(parts.next(), 8) && is_number(parts.next(), 6)
    })
}

/// Look through a whole folder. This can take a while.
pub fn look(root: &Path, with_repositories: bool) -> Found {
    let mut found = Found::default();
    let mut patterns: Vec<String> = ["(?d).DS_Store", "(?d)Thumbs.db"]
        .map(str::to_owned)
        .to_vec();
    patterns.push(format!("(?d){HIDDEN}*"));
    patterns.extend(PACKAGES.map(str::to_owned));
    if !with_repositories {
        // Also those that nobody has seen yet
        patterns.extend(REPOSITORIES.map(str::to_owned));
    }
    let mut own = BTreeSet::new();
    add(root, "", 0, with_repositories, &mut found, &mut own);
    patterns.extend(own);
    found.patterns = patterns;
    found
}

fn add(
    folder: &Path,
    path: &str,
    depth: usize,
    with_repositories: bool,
    found: &mut Found,
    own: &mut BTreeSet<String>,
) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    let mut names: Vec<(String, bool)> = Vec::new();
    for entry in entries.flatten() {
        let is_folder = entry.file_type().is_ok_and(|t| t.is_dir());
        // A name with a line break would be two lines in the list.
        if let Ok(name) = entry.file_name().into_string()
            && !name.contains(['\n', '\r'])
        {
            names.push((name, is_folder));
        }
    }
    let is_repository = names.iter().any(|(n, _)| REPOSITORIES.contains(&&**n));
    if is_repository && !with_repositories && !path.is_empty() {
        own.insert(pattern(path));
        found.repositories.push(path.to_owned());
        return;
    }
    let below = |name: &str| match path {
        "" => name.to_owned(),
        path => format!("{path}/{name}"),
    };
    for (name, is_folder) in &names {
        if found.files >= MOST || matches!(&**name, ".stversions" | ".stfolder") {
            continue;
        }
        found.files += 1;
        if *is_folder && depth < DEEPEST {
            let inside = folder.join(name);
            add(
                &inside,
                &below(name),
                depth + 1,
                with_repositories,
                found,
                own,
            );
            continue;
        }
        // While a database is used, a second file has what isn't in the first one yet.
        for end in ["-wal", "-journal"] {
            if let Some(database) = name.strip_suffix(end)
                && names.iter().any(|(n, _)| n == database)
            {
                own.insert(pattern(&below(database)));
                own.insert(format!("{}-*", pattern(&below(database))));
            }
        }
        if is_conflict(name) && found.conflicts.len() < 1000 {
            found.conflicts.push(below(name));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Folder;

    #[test]
    fn what_is_left_out() {
        let folder = Folder::new("ignores");
        for path in [
            "a.txt",
            "work/one [x]/.git/HEAD",
            "work/one [x]/src/main.rs",
            "mail/index.db",
            "mail/index.db-wal",
            "mail/other.db",
            "plan.sync-conflict-20261229-101112-ABCDEFG.txt",
            "about .sync-conflict-files.txt",
        ] {
            fs::write(folder.at(path), "").unwrap();
        }
        let found = look(&folder.0, false);
        let has = |line: &str| found.patterns.iter().any(|p| p == line);
        assert!(has(r"/work/one \[x\]") && has(".git") && has("/mail/index.db"));
        assert!(has("/mail/index.db-*") && !has("/mail/other.db"));
        assert_eq!(found.repositories, ["work/one [x]"]);
        assert_eq!(found.conflicts.len(), 1);
        let all = look(&folder.0, true);
        assert!(all.repositories.is_empty() && all.files > found.files);
        assert!(!all.patterns.iter().any(|p| p == ".git"));
    }
}

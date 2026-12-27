//! Git. A repository can say in its own config what Git should start, and an archive from someone else can have one in
//! it. So everything of that kind is off:
//!
//! - `core.fsmonitor` and hooks, by settings that come before those of the repository
//! - filters (`filter.<name>.clean` and so on), which have any names, so these are looked up first
//! - `textconv`, external diffs, signatures and the pager, by arguments
//! - servers: nothing is ever fetched, also not what a partial clone has left out, so no `ssh` or helper is started
//! - submodules, which have configs of their own
//!
//! Git doesn't trust folders of other users, unless they are in `safe.directory`. That stays as it is.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::repo::{Version, is_id};
use crate::state::{Change, State, Status};
use crate::tools::{Call, Run, Tool, Trouble};

/// What a repository can't change
const SETTINGS: [(&str, &str); 9] = [
    ("core.fsmonitor", "false"),
    ("core.hooksPath", "/dev/null"),
    ("core.pager", "cat"),
    ("core.sshCommand", "false"),
    ("credential.helper", ""),
    ("log.showSignature", "false"),
    ("protocol.allow", "never"),
    ("safe.bareRepository", "explicit"),
    ("submodule.recurse", "false"),
];

const ENVIRONMENT: [(&str, &str); 8] = [
    // It writes nothing, such as a newer index, so whoever works in there is never in the way.
    ("GIT_OPTIONAL_LOCKS", "0"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_NO_LAZY_FETCH", "1"),
    ("GIT_ALLOW_PROTOCOL", "none"),
    ("GIT_SSH_COMMAND", "false"),
    ("GIT_PAGER", "cat"),
    // Names of files are nothing else.
    ("GIT_LITERAL_PATHSPECS", "1"),
    ("GIT_ATTR_NOSYSTEM", "1"),
];

/// So much of a file is read at most.
const LARGEST: usize = 64 << 20;

/// Between the parts of a commit, which can't have it in them. There are two before each, and the names of files follow.
const FORMAT: &str = "--format=%x00%x00%H%x00%an%x00%at%x00%s%x00";

fn call(root: &Path) -> Call {
    let call = Call::new(Tool::Git, root).env(&ENVIRONMENT);
    with_settings(call, &[]).args(&["--no-pager"])
}

/// `more` is empty in what it sets.
fn with_settings(mut call: Call, more: &[OsString]) -> Call {
    let own = SETTINGS
        .iter()
        .map(|(k, v)| (OsString::from(k), OsString::from(v)));
    let more = more.iter().map(|k| (k.clone(), OsString::new()));
    let all: Vec<(OsString, OsString)> = own.chain(more).collect();
    call.env
        .retain(|(k, _)| !k.as_bytes().starts_with(b"GIT_CONFIG_"));
    // Unlike with `-c`, there can be a `=` in the names.
    call.env
        .push(("GIT_CONFIG_COUNT".into(), all.len().to_string().into()));
    for (i, (key, value)) in all.into_iter().enumerate() {
        call.env.push((format!("GIT_CONFIG_KEY_{i}").into(), key));
        call.env
            .push((format!("GIT_CONFIG_VALUE_{i}").into(), value));
    }
    call
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn path(bytes: &[u8]) -> PathBuf {
    // New folders end with a slash.
    let bytes = bytes.strip_suffix(b"/").unwrap_or(bytes);
    PathBuf::from(OsString::from_vec(bytes.to_vec()))
}

/// Whether Git agrees that this is the top of a repository that it trusts. A config could have files somewhere else.
pub fn open(run: &dyn Run, root: &Path) -> Result<(), Trouble> {
    let said = run.run(&call(root).args(&["rev-parse", "--show-toplevel"]))?;
    let top = path(said.strip_suffix(b"\n").unwrap_or(&said));
    match top == root || top.canonicalize().is_ok_and(|t| t == root) {
        true => Ok(()),
        false => Err(Trouble::Other(format!("the top is {}", top.display()))),
    }
}

/// The settings that have to be empty so that no filter runs: `filter.<name>.clean` and so on
fn filters(said: &[u8]) -> Vec<OsString> {
    let mut names: Vec<&[u8]> = said
        .split(|b| *b == 0)
        .filter_map(|key| Some(&key[..key.iter().rposition(|b| *b == b'.')?]))
        .filter(|name| name.len() > "filter.".len())
        .collect();
    names.sort_unstable();
    names.dedup();
    let parts = [".clean", ".smudge", ".process", ".required"];
    let all = names.iter().flat_map(|name| {
        parts.map(|part| {
            let mut key = OsStr::from_bytes(name).to_owned();
            key.push(part);
            key
        })
    });
    all.collect()
}

pub fn status(run: &dyn Run, root: &Path, with_new: bool) -> Result<Status, Trouble> {
    let mut ask = call(root).args(&["config", "-z", "--name-only", "--get-regexp", r"^filter\."]);
    ask.may_be_empty = true;
    let filters = filters(&run.run(&ask)?);
    let new = match with_new {
        true => "--untracked-files=normal",
        false => "--untracked-files=no",
    };
    let ask = with_settings(call(root), &filters).args(&[
        "status",
        "--porcelain=v2",
        "--branch",
        "-z",
        "--ignore-submodules=all",
        new,
    ]);
    Ok(read_status(&run.run(&ask)?))
}

/// What is after so many fields with spaces in between
fn after(line: &[u8], fields: usize) -> &[u8] {
    line.splitn(fields + 1, |b| *b == b' ')
        .nth(fields)
        .unwrap_or_default()
}

fn state_of(letters: &[u8]) -> State {
    let has = |letter| letters.contains(&letter);
    match () {
        () if has(b'D') => State::Deleted,
        () if has(b'A') => State::Added,
        () if has(b'R') || has(b'C') => State::Renamed,
        () => State::Modified,
    }
}

/// `--porcelain=v2 -z`
fn read_status(said: &[u8]) -> Status {
    let mut status = Status::default();
    let mut commit = String::new();
    let mut lines = said.split(|b| *b == 0);
    while let Some(line) = lines.next() {
        let letters = line.get(2..4).unwrap_or_default();
        match line.first() {
            Some(b'#') => read_header(&text(line), &mut status, &mut commit),
            Some(b'1') => {
                let change = Change::new(path(after(line, 8)), state_of(letters));
                status.changes.push(change);
            }
            Some(b'2') => {
                let mut change = Change::new(path(after(line, 9)), state_of(letters));
                change.from = lines.next().map(path);
                status.changes.push(change);
            }
            Some(b'u') => {
                let change = Change::new(path(after(line, 10)), State::Conflict);
                status.changes.push(change);
            }
            Some(b'?') => {
                let change = Change::new(path(after(line, 1)), State::Untracked);
                status.changes.push(change);
            }
            _ => {}
        }
    }
    if status.branch.is_empty() {
        status.branch = commit.chars().take(8).collect();
    }
    status
}

fn read_header(line: &str, status: &mut Status, commit: &mut String) {
    let mut words = line.split(' ').skip(1);
    let (name, first) = (words.next(), words.next().unwrap_or_default());
    match name {
        Some("branch.oid") if is_id(first) => first.clone_into(commit),
        Some("branch.head") if first != "(detached)" => first.clone_into(&mut status.branch),
        Some("branch.ab") => {
            let number = |word: &str| word.get(1..).and_then(|n| n.parse().ok()).unwrap_or(0);
            status.ahead = number(first);
            status.behind = words.next().map_or(0, number);
        }
        _ => {}
    }
}

/// The versions of a file, the last one first, also from when it was called something else
pub fn history(
    run: &dyn Run,
    root: &Path,
    file: &Path,
    most: usize,
) -> Result<Vec<Version>, Trouble> {
    let ask = call(root)
        .args(&[
            "log",
            "-z",
            "--follow",
            "--find-renames",
            "--name-status",
            "--no-ext-diff",
            "--no-textconv",
            "--no-show-signature",
            "--no-color",
            "--no-notes",
            "--encoding=UTF-8",
            FORMAT,
        ])
        .arg(format!("--max-count={most}"))
        .arg("--")
        .arg(file);
    match run.run(&ask) {
        Ok(said) => Ok(read_history(&said, file)),
        Err(Trouble::Other(why)) if why.contains("does not have any commits") => Ok(Vec::new()),
        Err(trouble) => Err(trouble),
    }
}

/// Commits as `FORMAT` has them, each with `M\0name` or `R100\0old\0new` after it
fn read_history(said: &[u8], file: &Path) -> Vec<Version> {
    let mut parts = said
        .split(|b| *b == 0)
        .map(|p| p.strip_prefix(b"\n").unwrap_or(p));
    let mut all: Vec<Version> = Vec::new();
    while let Some(part) = parts.next() {
        let id = text(part);
        if is_id(&id) {
            let mut next = || parts.next().map(text).unwrap_or_default();
            all.push(Version {
                id,
                author: next(),
                time: next().parse().unwrap_or(0),
                title: next(),
                path: file.to_owned(),
                is_gone: false,
            });
            continue;
        }
        let letter = part.first().copied().unwrap_or_default();
        let is_state = part.len() <= 4 && part[part.len().min(1)..].iter().all(u8::is_ascii_digit);
        let Some(version) = all.last_mut().filter(|_| is_state) else {
            continue;
        };
        match letter {
            b'R' | b'C' => {
                parts.next();
                version.path = parts.next().map(path).unwrap_or_default();
            }
            b'A' | b'M' | b'T' | b'D' | b'U' | b'X' => {
                version.path = parts.next().map(path).unwrap_or_default();
                version.is_gone = letter == b'D';
            }
            _ => {}
        }
    }
    all
}

/// What was in a file, as it is in the repository. `id` is a commit, or `None` for the last one.
pub fn read(run: &dyn Run, root: &Path, id: Option<&str>, file: &Path) -> Result<Vec<u8>, Trouble> {
    let mut name = OsString::from(id.unwrap_or("HEAD"));
    name.push(":");
    name.push(file);
    let mut ask = call(root).args(&["cat-file", "blob"]).arg(name);
    ask.most = LARGEST;
    let data = run.run(&ask)?;
    // Filters are off, so what Git LFS has isn't there. Nobody should get this note instead of their file.
    match data.starts_with(b"version https://git-lfs.github.com/spec/") {
        true => Err(Trouble::Elsewhere),
        false => Ok(data),
    }
}

pub fn branches(run: &dyn Run, root: &Path) -> Result<Vec<String>, Trouble> {
    let mut ask = call(root).args(&["for-each-ref", "--format=%(refname:short)", "refs/heads"]);
    ask.time = Duration::from_secs(10);
    let said = text(&run.run(&ask)?);
    Ok(said.lines().map(str::to_owned).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_of_any_name_are_off() {
        let said = b"filter.lfs.clean\0filter.lfs.process\0filter.a=b.c.clean\0";
        let all = filters(said);
        let all: Vec<_> = all.iter().map(|f| f.to_string_lossy()).collect();
        assert_eq!(all.len(), 8, "{all:?}");
        assert_eq!(all[0], "filter.a=b.c.clean");
        assert!(all.iter().any(|f| f == "filter.lfs.process"));
        let call = with_settings(call(Path::new("/r")), &filters(said));
        let get = |name: &str| {
            let mut found = call.env.iter().filter(|(k, _)| k == name);
            let value = found.next().map(|(_, v)| v.to_string_lossy().into_owned());
            assert!(found.next().is_none(), "{name} is there twice");
            value.unwrap_or_default()
        };
        assert_eq!(get("GIT_CONFIG_COUNT"), "17");
        assert_eq!(get("GIT_CONFIG_KEY_0"), "core.fsmonitor");
        assert_eq!(get("GIT_CONFIG_VALUE_0"), "false");
        assert_eq!(get("GIT_CONFIG_KEY_9"), "filter.a=b.c.clean");
        assert_eq!(get("GIT_CONFIG_VALUE_9"), "");
        assert!(filters(b"").is_empty());
    }

    #[test]
    fn a_status() {
        let said = b"# branch.oid 1234567890123456789012345678901234567890\0# branch.head main\0\
            # branch.upstream origin/main\0# branch.ab +2 -1\0\
            1 .M N... 100644 100644 100644 aaa bbb src/a b.rs\0\
            1 A. N... 000000 100644 100644 000 bbb new.rs\0\
            1 .D N... 100644 100644 000000 aaa aaa gone.rs\0\
            2 R. N... 100644 100644 100644 aaa aaa R100 to.rs\0from here.rs\0\
            u UU N... 100644 100644 100644 100644 a b c both.rs\0\
            ? build/\0? note.txt\0";
        let status = read_status(said);
        assert_eq!(
            (&*status.branch, status.ahead, status.behind),
            ("main", 2, 1)
        );
        let all = status.changes.iter();
        let all: Vec<_> = all
            .map(|c| format!("{} {}", c.state.name(), c.path.display()))
            .collect();
        let wanted = [
            "modified src/a b.rs",
            "added new.rs",
            "deleted gone.rs",
            "renamed to.rs",
            "conflict both.rs",
            "untracked build",
            "untracked note.txt",
        ];
        assert_eq!(all, wanted);
        assert_eq!(status.changes[3].from, Some("from here.rs".into()));
    }

    #[test]
    fn without_a_branch() {
        let id = "1234567890123456789012345678901234567890";
        let said = format!("# branch.oid {id}\0# branch.head (detached)\0");
        assert_eq!(read_status(said.as_bytes()).branch, "12345678");
        let said = b"# branch.oid (initial)\0# branch.head main\0";
        assert_eq!(read_status(said).branch, "main");
    }

    #[test]
    fn a_history() {
        let [a, b, c] = ["a", "b", "c"].map(|l| l.repeat(40));
        let said = format!(
            "\0\0{a}\0Ana\01700000300\0Say more\0\0\nM\0new.txt\0\
             \0\0{b}\0\01700000200\0\0\0\nR095\0old.txt\0new.txt\0\
             \0\0{c}\0Ana\01700000100\0Begin\0\nA\0old.txt\0"
        );
        let all = read_history(said.as_bytes(), Path::new("new.txt"));
        let all: Vec<_> = all
            .iter()
            .map(|v| (&*v.author, v.time, &*v.title, v.path.to_str().unwrap()))
            .collect();
        let wanted = [
            ("Ana", 1_700_000_300, "Say more", "new.txt"),
            ("", 1_700_000_200, "", "new.txt"),
            ("Ana", 1_700_000_100, "Begin", "old.txt"),
        ];
        assert_eq!(all, wanted);
    }

    #[test]
    fn names_that_look_like_something_else() {
        let id = "a".repeat(40);
        let said = format!("\0\0{id}\0{id}\01\0M\0\0\nD\0{id}\0");
        let all = read_history(said.as_bytes(), Path::new("x"));
        assert_eq!(all.len(), 1);
        assert_eq!((&*all[0].title, all[0].is_gone), ("M", true));
        assert_eq!(all[0].path, Path::new(&id));
    }
}

//! Mercurial. A repository can have an `hgrc`, whose extensions and hooks are programs. `HGRCSKIPREPO` has it leave that
//! out, which is there from 5.3 on. Older ones aren't used. The settings of the user still count.

use std::path::Path;

use crate::repo::Version;
use crate::state::{Change, State, Status};
use crate::tools::{Call, Run, Tool, Trouble};

const LARGEST: usize = 64 << 20;

fn call(root: &Path) -> Call {
    let environment = [
        ("HGRCSKIPREPO", "1"),
        ("HGPLAIN", "1"),
        ("HGENCODING", "utf-8"),
    ];
    let call = Call::new(Tool::Hg, root).env(&environment);
    call.args(&["--noninteractive"])
}

/// Exactly this file, whatever is in its name
fn pattern(file: &Path) -> std::ffi::OsString {
    let mut name = std::ffi::OsString::from("path:");
    name.push(file);
    name
}

pub fn status(run: &dyn Run, root: &Path) -> Result<Status, Trouble> {
    let ask = call(root).args(&[
        "status",
        "--print0",
        "--modified",
        "--added",
        "--removed",
        "--deleted",
        "--unknown",
    ]);
    let said = run.run(&ask)?;
    // Both are files that only have the name in them.
    let first = |name: &str| {
        let text = std::fs::read_to_string(root.join(".hg").join(name)).unwrap_or_default();
        let line = text.lines().next().unwrap_or_default().trim().to_owned();
        (!line.is_empty()).then_some(line)
    };
    let branch = first("bookmarks.current").or_else(|| first("branch"));
    Ok(Status {
        branch: branch.unwrap_or_else(|| "default".to_owned()),
        changes: read_status(&said),
        ..Status::default()
    })
}

fn read_status(said: &[u8]) -> Vec<Change> {
    use std::os::unix::ffi::OsStrExt;
    let read = |line: &[u8]| {
        let state = match line.first()? {
            b'M' => State::Modified,
            b'A' => State::Added,
            b'R' | b'!' => State::Deleted,
            b'?' => State::Untracked,
            _ => return None,
        };
        let name = std::ffi::OsStr::from_bytes(line.get(2..)?);
        Some(Change::new(name, state))
    };
    said.split(|b| *b == 0).filter_map(read).collect()
}

pub fn history(
    run: &dyn Run,
    root: &Path,
    file: &Path,
    most: usize,
) -> Result<Vec<Version>, Trouble> {
    let template = r"{node}\0{author|person}\0{date|hgdate}\0{desc|firstline}\0";
    let ask = call(root)
        .args(&["log", "--template", template])
        .arg(format!("--limit={most}"))
        .arg("--")
        .arg(pattern(file));
    Ok(Version::read_all(&run.run(&ask)?, file))
}

pub fn read(run: &dyn Run, root: &Path, id: Option<&str>, file: &Path) -> Result<Vec<u8>, Trouble> {
    let mut ask = call(root)
        .args(&["cat"])
        .arg(format!("--rev={}", id.unwrap_or(".")))
        .arg("--")
        .arg(pattern(file));
    ask.most = LARGEST;
    run.run(&ask)
}

pub fn branches(run: &dyn Run, root: &Path) -> Result<Vec<String>, Trouble> {
    let ask = call(root).args(&["branches", "--template", r"{branch}\0"]);
    let said = run.run(&ask)?;
    let said = String::from_utf8_lossy(&said);
    let all = said.split('\0').filter(|n| !n.is_empty());
    Ok(all.map(str::to_owned).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status() {
        let all = read_status(b"M a b.txt\0A new\0R gone\0! lost\0? note\0");
        let all: Vec<_> = all
            .iter()
            .map(|c| format!("{} {}", c.state.name(), c.path.display()))
            .collect();
        let wanted = [
            "modified a b.txt",
            "added new",
            "deleted gone",
            "deleted lost",
            "untracked note",
        ];
        assert_eq!(all, wanted);
    }

    #[test]
    fn its_own_config_is_left_out() {
        let call = call(Path::new("/r"));
        assert!(call.env.iter().any(|(k, _)| k == "HGRCSKIPREPO"));
        assert_eq!(pattern(Path::new("set:x")), "path:set:x");
    }
}

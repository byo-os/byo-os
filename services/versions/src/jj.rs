//! Jujutsu. Most of its repositories are also ones of Git, with a `.git` next to the `.jj`. Those are read with Git, and this
//! only knows the name of the bookmark.
//!
//! `--ignore-working-copy` is always there: otherwise each command would put the files as they are now into a commit, which
//! is a change that nobody has asked for, and could start programs of the config (`fsmonitor`, signing). So in repositories
//! without a `.git`, what is different is what it was when someone used `jj` last.

use std::path::{Path, PathBuf};

use crate::repo::Version;
use crate::state::{Change, State, Status};
use crate::tools::{Call, Run, Tool, Trouble};

const LARGEST: usize = 64 << 20;

fn call(root: &Path) -> Call {
    Call::new(Tool::Jj, root).args(&[
        "--ignore-working-copy",
        "--no-pager",
        "--color=never",
        "--quiet",
        "--config=ui.paginate=\"never\"",
        "--config=fsmonitor.backend=\"none\"",
        "--config=core.fsmonitor=\"none\"",
        "--config=signing.behavior=\"drop\"",
    ])
}

/// A file as a pattern that nothing else fits, if its name can be written like that
fn pattern(file: &Path) -> Result<String, Trouble> {
    let name = file.to_str().filter(|n| !n.contains(char::is_control));
    let name = name.ok_or_else(|| Trouble::Other("odd name".into()))?;
    let name = name.replace('\\', "\\\\").replace('"', "\\\"");
    Ok(format!("root-file:\"{name}\""))
}

/// The bookmark that the files belong to, or the start of the change if there is none
pub fn bookmark(run: &dyn Run, root: &Path) -> Result<String, Trouble> {
    let names = call(root).args(&[
        "log",
        "--no-graph",
        "--limit=1",
        "--revisions=heads(::@ & bookmarks())",
        r#"--template=local_bookmarks.map(|b| b.name()).join("\0")"#,
    ]);
    let said = run.run(&names).unwrap_or_default();
    let name = String::from_utf8_lossy(&said);
    let name = name.split('\0').next().unwrap_or_default().trim();
    if !name.is_empty() {
        return Ok(name.to_owned());
    }
    let change = call(root).args(&[
        "log",
        "--no-graph",
        "--limit=1",
        "--revisions=@",
        "--template=change_id.short(8)",
    ]);
    let said = run.run(&change)?;
    Ok(String::from_utf8_lossy(&said).trim().to_owned())
}

pub fn status(run: &dyn Run, root: &Path) -> Result<Status, Trouble> {
    let ask = call(root).args(&["diff", "--summary", "-r", "@"]);
    let said = run.run(&ask)?;
    Ok(Status {
        branch: bookmark(run, root)?,
        changes: read_summary(&String::from_utf8_lossy(&said)),
        ..Status::default()
    })
}

/// `src/{a.rs => b.rs}` is a new name in a folder.
fn both_names(text: &str) -> Option<(PathBuf, PathBuf)> {
    let (start, rest) = text.split_once('{')?;
    let (old, rest) = rest.split_once(" => ")?;
    let (new, end) = rest.split_once('}')?;
    // One of them can be empty, if a folder came or went.
    let whole = |middle: &str| PathBuf::from(format!("{start}{middle}{end}").replace("//", "/"));
    Some((whole(old), whole(new)))
}

fn read_summary(said: &str) -> Vec<Change> {
    let read = |line: &str| {
        let (letter, name) = line.split_once(' ')?;
        let state = match letter {
            "M" => State::Modified,
            "A" => State::Added,
            "D" => State::Deleted,
            "R" | "C" => {
                let (old, new) = both_names(name)?;
                let mut change = Change::new(new, State::Renamed);
                change.from = Some(old);
                return Some(change);
            }
            _ => return None,
        };
        Some(Change::new(name, state))
    };
    said.lines().filter_map(read).collect()
}

pub fn history(
    run: &dyn Run,
    root: &Path,
    file: &Path,
    most: usize,
) -> Result<Vec<Version>, Trouble> {
    let template = r#"commit_id ++ "\0" ++ author.name() ++ "\0" ++ author.timestamp().format("%s") ++ "\0" ++ description.first_line() ++ "\0""#;
    let ask = call(root)
        .args(&["log", "--no-graph"])
        .arg(format!("--limit={most}"))
        .arg(format!("--revisions=::@- & files({})", pattern(file)?))
        .arg(format!("--template={template}"));
    Ok(Version::read_all(&run.run(&ask)?, file))
}

pub fn read(run: &dyn Run, root: &Path, id: Option<&str>, file: &Path) -> Result<Vec<u8>, Trouble> {
    let mut ask = call(root)
        .args(&["file", "show"])
        .arg(format!("--revision={}", id.unwrap_or("@-")))
        .arg("--")
        .arg(pattern(file)?);
    ask.most = LARGEST;
    run.run(&ask)
}

pub fn branches(run: &dyn Run, root: &Path) -> Result<Vec<String>, Trouble> {
    let ask = call(root).args(&["bookmark", "list", r#"--template=name ++ "\0""#]);
    let said = run.run(&ask)?;
    let said = String::from_utf8_lossy(&said);
    let mut all: Vec<String> = said.split('\0').map(|n| n.trim().to_owned()).collect();
    all.retain(|n| !n.is_empty());
    all.dedup();
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_summary() {
        let all = read_summary(
            "M a b.txt\nA new.rs\nD gone\nR src/{x.rs => y.rs}\nR {old => new}/z\nR a/{ => b}/c\nodd",
        );
        let all: Vec<_> = all
            .iter()
            .map(|c| format!("{} {}", c.state.name(), c.path.display()))
            .collect();
        let wanted = [
            "modified a b.txt",
            "added new.rs",
            "deleted gone",
            "renamed src/y.rs",
            "renamed new/z",
            "renamed a/b/c",
        ];
        assert_eq!(all, wanted);
        assert_eq!(both_names("a/{ => b}/c").unwrap().0, Path::new("a/c"));
    }

    #[test]
    fn names_are_only_names() {
        let name = pattern(Path::new(r#"a") | all() & ("\b"#)).unwrap();
        assert_eq!(name, r#"root-file:"a\") | all() & (\"\\b""#);
        assert!(pattern(Path::new("a\nb")).is_err());
    }

    #[test]
    fn files_are_never_put_into_commits() {
        let call = call(Path::new("/r"));
        assert!(call.args.iter().any(|a| a == "--ignore-working-copy"));
    }
}

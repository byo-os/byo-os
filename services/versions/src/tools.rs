//! Runs Git, Jujutsu and Mercurial, in a way that nothing in a folder from someone else can start a program. What is
//! switched off for each of them is where its arguments are made: `git.rs`, `jj.rs` and `hg.rs`.
//!
//! There is no shell, nothing they could ask, and an end to how long they take and how much they say.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tool {
    Git,
    Jj,
    Hg,
}

impl Tool {
    pub fn program(self) -> &'static str {
        match self {
            Self::Git => "git",
            Self::Jj => "jj",
            Self::Hg => "hg",
        }
    }

    /// What people call it
    pub fn name(self) -> &'static str {
        match self {
            Self::Git => "Git",
            Self::Jj => "Jujutsu",
            Self::Hg => "Mercurial",
        }
    }

    /// In `services/components/list`
    pub fn component(self) -> &'static str {
        match self {
            Self::Git => "git",
            Self::Jj => "jujutsu",
            Self::Hg => "mercurial",
        }
    }

    /// The first version that has all switches that we need to run it safely
    fn least(self) -> (u32, u32) {
        match self {
            // `GIT_CONFIG_COUNT`
            Self::Git => (2, 31),
            // `--config`
            Self::Jj => (0, 25),
            // `HGRCSKIPREPO`
            Self::Hg => (5, 3),
        }
    }
}

/// Why something isn't known
#[derive(Debug, Clone, PartialEq)]
pub enum Trouble {
    /// There is no repository.
    Nowhere,
    Missing(Tool),
    /// It is older than what we can run safely.
    Old(Tool),
    /// The folder belongs to someone else, and its program doesn't trust it because of that.
    Untrusted,
    Slow,
    Large,
    /// It is only a note about where the real content is.
    Elsewhere,
    Other(String),
}

impl Trouble {
    /// The word for programs
    pub fn word(&self) -> &'static str {
        match self {
            Self::Nowhere => "nowhere",
            Self::Missing(_) => "missing",
            Self::Old(_) => "old",
            Self::Untrusted => "untrusted",
            Self::Slow => "slow",
            Self::Large => "large",
            Self::Elsewhere => "elsewhere",
            Self::Other(_) => "failed",
        }
    }

    /// For people
    pub fn text(&self) -> String {
        match self {
            Self::Nowhere => "This item isn’t under version control.".to_owned(),
            Self::Missing(tool) => format!("{} isn’t installed.", tool.name()),
            Self::Old(tool) => {
                let (major, minor) = tool.least();
                format!("{} {major}.{minor} or later is required.", tool.name())
            }
            Self::Untrusted => {
                "This folder belongs to another user, so Git doesn’t trust it.".to_owned()
            }
            Self::Slow => "The version history is taking too long to load.".to_owned(),
            Self::Large => "This version is too large to show.".to_owned(),
            Self::Elsewhere => {
                "The content of this version is stored on a server, not on this computer."
                    .to_owned()
            }
            Self::Other(_) => "The version history can’t be read.".to_owned(),
        }
    }
}

/// Something to run
#[derive(Debug, Clone)]
pub struct Call {
    pub tool: Tool,
    pub root: PathBuf,
    pub args: Vec<OsString>,
    pub env: Vec<(OsString, OsString)>,
    /// How much it may say, in bytes
    pub most: usize,
    pub time: Duration,
    /// It ends with 1 if it has found nothing.
    pub may_be_empty: bool,
}

impl Call {
    pub fn new(tool: Tool, root: &Path) -> Self {
        Self {
            tool,
            root: root.to_owned(),
            args: Vec::new(),
            env: Vec::new(),
            most: 32 << 20,
            time: Duration::from_secs(30),
            may_be_empty: false,
        }
    }

    pub fn arg(mut self, arg: impl AsRef<OsStr>) -> Self {
        self.args.push(arg.as_ref().to_owned());
        self
    }

    pub fn args(mut self, args: &[&str]) -> Self {
        self.args.extend(args.iter().map(OsString::from));
        self
    }

    pub fn env(mut self, all: &[(&str, &str)]) -> Self {
        let all = all.iter();
        self.env.extend(all.map(|(k, v)| (k.into(), v.into())));
        self
    }
}

/// Whoever runs them. Tests have answers of their own.
pub trait Run: Send + Sync {
    fn run(&self, call: &Call) -> Result<Vec<u8>, Trouble>;
}

/// The programs of this computer
#[derive(Default)]
pub struct Programs {
    /// Those that were found, and are new enough
    known: Mutex<HashMap<Tool, PathBuf>>,
}

impl Programs {
    fn find(&self, tool: Tool) -> Result<PathBuf, Trouble> {
        let known = self.known.lock().ok().and_then(|k| k.get(&tool).cloned());
        if let Some(path) = known.filter(|p| p.exists()) {
            return Ok(path);
        }
        let path = program(tool).ok_or(Trouble::Missing(tool))?;
        let mut call = Call::new(tool, Path::new("/")).args(&["--version"]);
        call.time = Duration::from_secs(10);
        let said = execute(&path, &call)?;
        let version = version(&String::from_utf8_lossy(&said));
        if version.is_none_or(|v| v < tool.least()) {
            return Err(Trouble::Old(tool));
        }
        if let Ok(mut known) = self.known.lock() {
            known.insert(tool, path.clone());
        }
        Ok(path)
    }
}

impl Run for Programs {
    fn run(&self, call: &Call) -> Result<Vec<u8>, Trouble> {
        execute(&self.find(call.tool)?, call)
    }
}

#[cfg(not(target_os = "macos"))]
fn program(tool: Tool) -> Option<PathBuf> {
    byo_kit::component::program(tool.program())
}

/// `/usr/bin/git` on a Mac only opens a window that offers to install the developer tools, if they aren't there. So it
/// is looked for where they have it.
#[cfg(target_os = "macos")]
fn program(tool: Tool) -> Option<PathBuf> {
    let found = byo_kit::component::program(tool.program());
    if tool != Tool::Git || found.as_deref() != Some(Path::new("/usr/bin/git")) {
        return found;
    }
    let all = [
        "/opt/homebrew/bin/git",
        "/usr/local/bin/git",
        "/opt/local/bin/git",
        "/Library/Developer/CommandLineTools/usr/bin/git",
        "/Applications/Xcode.app/Contents/Developer/usr/bin/git",
    ];
    all.iter().map(PathBuf::from).find(|p| p.is_file())
}

/// `git version 2.39.3 (Apple Git-146)`, `jj 0.31.0-abc`, `Mercurial Distributed SCM (version 6.8)`
fn version(text: &str) -> Option<(u32, u32)> {
    let words = text.split(|c: char| c.is_whitespace() || "()".contains(c));
    let mut words = words.filter(|w| w.starts_with(|c: char| c.is_ascii_digit()));
    let mut parts = words.find(|w| w.contains('.'))?.split(['.', '-', '+']);
    let mut number = || {
        let part = parts.next()?;
        let end = part.find(|c: char| !c.is_ascii_digit());
        part[..end.unwrap_or(part.len())].parse().ok()
    };
    Some((number()?, number()?))
}

/// Whether a variable of ours could change what these do. Where people have their own settings stays.
fn is_removed(name: &str) -> bool {
    let is_place = [
        "GIT_CONFIG_GLOBAL",
        "GIT_CONFIG_SYSTEM",
        "HGRCPATH",
        "JJ_CONFIG",
    ];
    let is_theirs = ["GIT_", "HG", "JJ_"].iter().any(|s| name.starts_with(s));
    is_theirs && !is_place.contains(&name)
}

fn execute(program: &Path, call: &Call) -> Result<Vec<u8>, Trouble> {
    let mut command = Command::new(program);
    command.args(&call.args).current_dir(&call.root);
    for (name, _) in std::env::vars_os() {
        if is_removed(&name.to_string_lossy()) {
            command.env_remove(name);
        }
    }
    command.env("LC_ALL", "C").env("PAGER", "cat");
    command.envs(call.env.iter().map(|(k, v)| (k, v)));
    command.stdin(Stdio::null());
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    command.process_group(0);
    let failed = |e: std::io::Error| Trouble::Other(e.to_string());
    let mut child = command.spawn().map_err(failed)?;
    let said = listen(child.stdout.take(), call.most as u64 + 1);
    let errors = listen(child.stderr.take(), 16 * 1024);
    let end = Instant::now() + call.time;
    let data = said.recv_timeout(call.time);
    let is_large = data.as_ref().is_ok_and(|d| d.len() > call.most);
    let code = match (&data, is_large) {
        (Ok(_), false) => wait(&mut child, end),
        _ => None,
    };
    let Some(code) = code else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(if is_large {
            Trouble::Large
        } else {
            Trouble::Slow
        });
    };
    let data = data.unwrap_or_default();
    if code == 0 || code == 1 && call.may_be_empty && data.is_empty() {
        return Ok(data);
    }
    let errors = errors.recv_timeout(Duration::from_secs(1));
    let errors = String::from_utf8_lossy(&errors.unwrap_or_default()).into_owned();
    tracing::debug!("{} in {}: {errors}", program.display(), call.root.display());
    Err(match errors.contains("dubious ownership") {
        true => Trouble::Untrusted,
        false => Trouble::Other(errors),
    })
}

/// Everything that comes out of a pipe, up to a limit, once that ends
fn listen(from: Option<impl Read + Send + 'static>, most: u64) -> mpsc::Receiver<Vec<u8>> {
    let (sender, all) = mpsc::channel();
    std::thread::spawn(move || {
        let mut data = Vec::new();
        let Some(mut from) = from else {
            return drop(sender.send(data));
        };
        let _ = from.by_ref().take(most).read_to_end(&mut data);
        let _ = sender.send(data);
        // Whoever says more shouldn't end because of that.
        let _ = std::io::copy(&mut from, &mut std::io::sink());
    });
    all
}

/// It has said everything, so it should end soon.
fn wait(child: &mut Child, end: Instant) -> Option<i32> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status.code().unwrap_or(-1)),
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(1)),
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        for (text, wanted) in [
            ("git version 2.39.3 (Apple Git-146)", Some((2, 39))),
            ("jj 0.31.0-8b2f1c", Some((0, 31))),
            (
                "Mercurial Distributed SCM (version 6.8)\n(see",
                Some((6, 8)),
            ),
            ("Mercurial Distributed SCM (version 6.8rc0)", Some((6, 8))),
            ("git", None),
            ("version 3", None),
        ] {
            assert_eq!(version(text), wanted, "{text}");
        }
    }

    #[test]
    fn variables_of_others() {
        for name in ["GIT_DIR", "GIT_EXTERNAL_DIFF", "HGPLAIN", "JJ_EDITOR"] {
            assert!(is_removed(name), "{name}");
        }
        for name in ["PATH", "HOME", "GIT_CONFIG_GLOBAL", "HGRCPATH"] {
            assert!(!is_removed(name), "{name}");
        }
    }
}

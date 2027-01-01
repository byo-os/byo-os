//! Runs restic, which does the actual work, and reads what it says. Everything in here is about one call of it, takes long, and
//! has to be in a thread.

mod read;
#[cfg(test)]
mod tests;

use std::ffi::{OsStr, OsString};
use std::io::{BufRead as _, BufReader, Read, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use std::{fs, io, thread};

use byo_kit::component::{self, list};
use byo_kit::folders;
use byo_kit::tr;
use rustix::process::{Pid, Signal, kill_process};
use serde_json::Value;

pub use read::{Found, Node, NodeKind, Progress, Summary, Version, escape};

use crate::password::Password;

/// How long restic may take to end by itself. It removes its lock and writes what it has.
const PATIENCE: Duration = Duration::from_secs(20);

/// Nothing that restic writes is longer than that. A list of all snapshots is one line.
const LONGEST: u64 = 64 * 1024 * 1024;

/// How many errors are kept, and how long each may be
const ERRORS: usize = 50;
const LINE: usize = 1000;

/// Ends what is running if it is set.
pub type Stop = Arc<AtomicBool>;

#[derive(Debug, Clone, PartialEq)]
pub enum Trouble {
    /// restic isn't installed.
    Missing,
    /// It is too old for this.
    Old,
    NoRepository,
    /// Another restic uses it.
    Locked,
    WrongPassword,
    Full,
    Stopped,
    Gone,
    Failed(String),
}

impl Trouble {
    /// For people, as a sentence
    pub fn text(&self) -> String {
        match self {
            Self::Missing => tr!("restic isn’t installed.").into(),
            Self::Old => tr!(
                "The installed version of restic is too old. Version 0.17 or later is required."
            )
            .into(),
            Self::NoRepository => tr!("There’s no backup at this location.").into(),
            Self::Locked => tr!("The backup is in use by another program.").into(),
            Self::WrongPassword => tr!("The password doesn’t match this backup.").into(),
            Self::Full => tr!("There isn’t enough space.").into(),
            Self::Stopped => tr!("It was stopped.").into(),
            Self::Gone => tr!("It isn’t in the backup.").into(),
            Self::Failed(why) if why.is_empty() => tr!("restic failed.").into(),
            Self::Failed(why) => tr!("restic failed: {error}", error = why),
        }
    }
}

impl From<io::Error> for Trouble {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Self::Full,
            _ => Self::Failed(e.to_string()),
        }
    }
}

pub type Result<T = ()> = std::result::Result<T, Trouble>;

/// Where a repository is
#[derive(Debug, Clone, PartialEq)]
pub enum Where {
    Folder(PathBuf),
    /// A socket that leads to a store
    Socket(PathBuf),
    /// The same for versions that don't know sockets
    #[cfg(test)]
    Port(u16),
}

impl Where {
    fn argument(&self) -> OsString {
        match self {
            Self::Folder(path) => path.into(),
            Self::Socket(path) => {
                let mut text = OsString::from("rest:http+unix://");
                text.push(path);
                text.push(":/");
                text
            }
            #[cfg(test)]
            Self::Port(port) => format!("rest:http://127.0.0.1:{port}/").into(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Repo {
    pub at: Where,
    pub password: Password,
    /// Don't use what restic remembers of it, to be sure that it is really there.
    pub is_fresh: bool,
    /// Don't write anything there, not even that we are reading. Others can't delete what we read, or don't.
    pub is_read_only: bool,
}

#[derive(Debug, Clone)]
pub struct Engine {
    program: PathBuf,
    pub version: Version,
    /// Has what restic remembers of repositories, and files that it is about to send
    cache: PathBuf,
}

/// What one call has led to
#[derive(Debug, Default)]
struct Outcome {
    code: i32,
    /// What it couldn't do, with the paths
    errors: Vec<(String, String)>,
    count: u64,
    /// Why it has ended
    last: String,
}

/// What a backup or something else is about to do with the files of someone
pub struct Backup<'a> {
    pub host: &'a str,
    pub paths: &'a [PathBuf],
    /// Patterns, as restic knows them
    pub exclude: &'a [String],
    /// The snapshot before it, so that files that are the same aren't read again
    pub parent: Option<&'a str>,
    pub is_partial: bool,
    /// Read all files, as something of theirs has been lost
    pub is_forced: bool,
    /// Files with lists for restic are here for as long as it runs.
    pub folder: &'a Path,
}

/// What `restore` has brought back
#[derive(Debug, Default, PartialEq)]
pub struct Restored {
    pub files: u64,
    pub bytes: u64,
    pub problems: u64,
}

/// Find restic: the one that we have downloaded, or that of the system. The newer one counts.
pub fn find() -> Option<PathBuf> {
    let own = list::find("restic").map(|e| list::own_folder().join(e.there));
    let own = own.filter(|p| component::is_program(p));
    own.or_else(|| component::program("restic"))
}

fn words(all: &[&str]) -> Vec<OsString> {
    all.iter().map(OsString::from).collect()
}

fn is_id(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// What is running, until it has ended. Whoever waits for its output can't look whether it should stop, so this does.
fn watch(mut child: Child, stop: &AtomicBool) -> io::Result<ExitStatus> {
    let mut asked: Option<Instant> = None;
    let mut pause = Duration::from_millis(5);
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        match asked {
            None if stop.load(Ordering::Relaxed) => {
                asked = Some(Instant::now());
                // It hasn't been waited for, so the number is surely still that of the child.
                if let Some(id) = i32::try_from(child.id()).ok().and_then(Pid::from_raw) {
                    let _ = kill_process(id, Signal::INT);
                }
            }
            Some(when) if when.elapsed() > PATIENCE => {
                let _ = child.kill();
            }
            _ => {}
        }
        thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(200));
    }
}

/// Read what restic complains about. Anything can be in there, such as names of files.
fn complaints(from: impl Read) -> Outcome {
    let mut outcome = Outcome::default();
    let mut reader = BufReader::new(from);
    let mut line = Vec::new();
    loop {
        line.clear();
        match (&mut reader).take(LONGEST).read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return outcome,
            Ok(_) => {}
        }
        let text = String::from_utf8_lossy(&line);
        let text = text.trim();
        let value: Value = serde_json::from_str(text).unwrap_or_default();
        let get = |v: &Value| byo_kit::out::clean(v.as_str().unwrap_or_default(), LINE);
        match value["message_type"].as_str() {
            Some("error") => {
                outcome.count += 1;
                let message = match &value["error"]["message"] {
                    Value::Null => &value["message"],
                    message => message,
                };
                if outcome.errors.len() < ERRORS {
                    outcome.errors.push((get(&value["item"]), get(message)));
                }
            }
            Some("exit_error") => outcome.last = get(&value["message"]),
            Some(_) => {}
            None if text.is_empty() => {}
            // More lines can follow, but this one says why it has ended.
            None if outcome.last.starts_with("Fatal") => {}
            None => outcome.last = byo_kit::out::clean(text, LINE),
        }
    }
}

impl Outcome {
    fn check(&self) -> Result {
        let has = |all: &[&str]| all.iter().any(|t| self.last.contains(t));
        // The codes are only there since version 0.17.
        Err(match self.code {
            0 => return Ok(()),
            10 => Trouble::NoRepository,
            11 => Trouble::Locked,
            12 => Trouble::WrongPassword,
            130 => Trouble::Stopped,
            _ if has(&["no space left", "507 ", "quota exceeded"]) => Trouble::Full,
            _ if has(&["wrong password or no key"]) => Trouble::WrongPassword,
            _ if has(&["unable to open config file", "repository does not exist"]) => {
                Trouble::NoRepository
            }
            _ if has(&["already locked", "unable to create lock"]) => Trouble::Locked,
            _ => Trouble::Failed(self.last.trim_start_matches("Fatal: ").to_owned()),
        })
    }
}

impl Engine {
    /// Ask restic what it is. `cache` is a folder of ours.
    pub fn new(program: PathBuf, cache: &Path) -> Result<Self> {
        let mut command = Command::new(&program);
        command.arg("version").env_clear().envs(environment(cache));
        let text = byo_kit::programs::ask(&mut command, Duration::from_secs(20));
        let version = text
            .as_deref()
            .and_then(Version::read)
            .ok_or(Trouble::Missing)?;
        folders::keep_private(cache)?;
        folders::keep_private(&cache.join("tmp"))?;
        Ok(Self {
            program,
            version,
            cache: cache.to_owned(),
        })
    }

    /// Whether it can use a store of another device
    pub fn knows_sockets(&self) -> bool {
        self.version >= Version(0, 17, 0)
    }

    fn command(&self, is_quiet: bool) -> Command {
        // Nobody should notice a backup. Each of these becomes the next one, so there is only one process.
        let mut all: Vec<OsString> = Vec::new();
        if is_quiet {
            if let Some(ionice) = component::program("ionice") {
                all.extend([ionice.into(), "-c3".into()]);
            }
            if let Some(nice) = component::program("nice") {
                all.extend([nice.into(), "-n".into(), "19".into()]);
            }
        }
        all.push(self.program.clone().into());
        let mut command = Command::new(&all[0]);
        command.args(&all[1..]);
        command
    }

    fn run(
        &self,
        repo: &Repo,
        args: Vec<OsString>,
        stop: &Stop,
        is_quiet: bool,
        mut line: impl FnMut(&[u8]),
    ) -> Result<Outcome> {
        if matches!(repo.at, Where::Socket(_)) && !self.knows_sockets() {
            return Err(Trouble::Old);
        }
        let no_cache = repo.is_fresh.then_some("--no-cache");
        let no_lock = repo.is_read_only.then_some("--no-lock");
        let mut child = self
            .command(is_quiet)
            .env_clear()
            .envs(environment(&self.cache))
            .args(["--json", "--password-file", "/dev/stdin", "--repo"])
            .arg(repo.at.argument())
            .args(no_cache)
            .args(no_lock)
            .args(args)
            .current_dir(&self.cache)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| match e.kind() {
                io::ErrorKind::NotFound => Trouble::Missing,
                _ => Trouble::from(e),
            })?;
        let (input, output, errors) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let watcher = {
            let stop = stop.clone();
            thread::spawn(move || watch(child, &stop))
        };
        if let Some(mut input) = input {
            // It may have ended already. It says why itself.
            let _ = input.write_all(repo.password.text().as_bytes());
        }
        let errors = errors.map(|e| thread::spawn(move || complaints(e)));
        let mut is_long = false;
        if let Some(output) = output {
            let mut reader = BufReader::new(output);
            let mut text = Vec::new();
            loop {
                text.clear();
                match (&mut reader).take(LONGEST).read_until(b'\n', &mut text) {
                    Ok(0) | Err(_) => break,
                    Ok(_) if text.len() as u64 >= LONGEST => is_long = true,
                    // It has to be read to its end, or restic would wait for us forever.
                    Ok(_) if is_long => {}
                    Ok(_) => line(&text),
                }
            }
        }
        let failed = || Trouble::Failed("it can’t be read".into());
        let status = watcher.join().map_err(|_| failed())??;
        let mut outcome = match errors {
            Some(errors) => errors.join().map_err(|_| failed())?,
            None => Outcome::default(),
        };
        if stop.load(Ordering::Relaxed) && !status.success() {
            return Err(Trouble::Stopped);
        }
        if is_long {
            return Err(failed());
        }
        // Without a code, something has killed it.
        outcome.code = status.code().unwrap_or(1);
        Ok(outcome)
    }

    /// Run something that only counts if all of it worked.
    fn all(
        &self,
        repo: &Repo,
        args: Vec<OsString>,
        stop: &Stop,
        is_quiet: bool,
    ) -> Result<Vec<u8>> {
        let mut text = Vec::new();
        let outcome = self.run(repo, args, stop, is_quiet, |line| {
            if (text.len() + line.len()) as u64 <= LONGEST {
                text.extend_from_slice(line);
            }
        })?;
        outcome.check()?;
        Ok(text)
    }

    /// Make a repository. Returns its ID.
    pub fn init(&self, repo: &Repo, stop: &Stop) -> Result<String> {
        let text = self.all(
            repo,
            words(&["init", "--repository-version", "2"]),
            stop,
            false,
        )?;
        read::initialized(&text).ok_or_else(|| Trouble::Failed("it has no ID".into()))
    }

    /// Make a repository in a folder of its own, whose key doesn't say who has made it. Those who store it could read that
    /// otherwise. Returns its ID, and the two files that a store needs: the config, and the key with its name.
    pub fn init_unnamed(
        &self,
        password: &Password,
        stop: &Stop,
    ) -> Result<(String, Vec<u8>, String, Vec<u8>)> {
        let folder = self.cache.join(format!("tmp/new-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        folders::keep_private(&folder)?;
        let result = (|| {
            let repo = Repo {
                at: Where::Folder(folder.join("repo")),
                password: password.clone(),
                is_fresh: true,
                is_read_only: false,
            };
            let id = self.init(&repo, stop)?;
            let keys = folder.join("repo/keys");
            let names = || -> io::Result<Vec<OsString>> {
                keys.read_dir()?.map(|e| Ok(e?.file_name())).collect()
            };
            let old = names()?;
            let file = folder.join("password");
            byo_kit::files::store(&file, password.text())?;
            let mut args = words(&[
                "key",
                "add",
                "--user",
                "byo",
                "--host",
                "byo",
                "--new-password-file",
            ]);
            args.push(file.into());
            self.all(&repo, args, stop, false)?;
            let new = names()?.into_iter().find(|n| !old.contains(n));
            let new = new.ok_or_else(|| Trouble::Failed("there is no new key".into()))?;
            let name = new.to_str().filter(|n| is_id(n));
            let name = name.ok_or_else(|| Trouble::Failed("the key has an odd name".into()))?;
            let config = fs::read(folder.join("repo/config"))?;
            Ok((id, config, name.to_owned(), fs::read(keys.join(&new))?))
        })();
        let _ = fs::remove_dir_all(&folder);
        result
    }

    /// The ID of a repository, which also tells whether the password is right
    pub fn id(&self, repo: &Repo, stop: &Stop) -> Result<String> {
        let text = self.all(repo, words(&["cat", "config"]), stop, false)?;
        read::config_id(&text).ok_or_else(|| Trouble::Failed("it has no ID".into()))
    }

    /// Remove locks of those that have crashed. Others stay.
    pub fn unlock(&self, repo: &Repo, stop: &Stop) -> Result {
        self.all(repo, words(&["unlock"]), stop, false).map(drop)
    }

    pub fn backup(
        &self,
        repo: &Repo,
        backup: &Backup,
        stop: &Stop,
        mut progress: impl FnMut(Progress),
    ) -> Result<Summary> {
        use std::os::unix::ffi::OsStrExt as _;
        let (list, exclude) = (backup.folder.join("paths"), backup.folder.join("exclude"));
        let mut paths = Vec::new();
        for path in backup.paths {
            paths.extend_from_slice(path.as_os_str().as_bytes());
            paths.push(0);
        }
        byo_kit::files::store(&list, paths)?;
        byo_kit::files::store(&exclude, backup.exclude.join("\n"))?;
        let mut args = words(&["backup", "--host", backup.host, "--tag", "byo"]);
        if backup.is_partial {
            args.extend(words(&["--tag", "partial"]));
        }
        if let Some(parent) = backup.parent.filter(|p| is_id(p)) {
            args.extend(words(&["--parent", parent]));
        }
        if backup.is_forced {
            args.push("--force".into());
        }
        args.extend(words(&[
            "--one-file-system",
            "--exclude-caches",
            "--retry-lock",
            "2m",
        ]));
        if cfg!(target_os = "macos") && self.version >= Version(0, 19, 0) {
            args.push("--exclude-cloud-files".into());
        }
        if matches!(repo.at, Where::Socket(_)) {
            // With a slow connection, less has to be sent again if it is lost.
            args.extend(words(&["--pack-size", "8", "-o", "rest.connections=2"]));
        }
        args.extend(words(&["--group-by", "host,tags", "--exclude-file"]));
        args.push(exclude.clone().into());
        args.push("--files-from-raw".into());
        args.push(list.clone().into());
        let mut summary = None;
        let outcome = self.run(repo, args, stop, true, |line| match read::backup(line) {
            Some(read::Said::Progress(now)) => progress(now),
            Some(read::Said::Summary(last)) => summary = Some(last),
            None => {}
        });
        let _ = fs::remove_file(&list);
        let _ = fs::remove_file(&exclude);
        let outcome = outcome?;
        // With 3, there is a snapshot, but some files couldn't be read.
        if outcome.code != 3 {
            outcome.check()?;
        }
        let mut summary =
            summary.ok_or_else(|| Trouble::Failed("it hasn’t said what it did".into()))?;
        summary.unread = outcome.count;
        summary.errors = outcome.errors;
        Ok(summary)
    }

    /// Those of one device, the oldest one first
    pub fn snapshots(&self, repo: &Repo, stop: &Stop) -> Result<Vec<Found>> {
        let text = self.all(repo, words(&["snapshots", "--tag", "byo"]), stop, false)?;
        read::snapshots(&text).ok_or_else(|| Trouble::Failed("its list can’t be read".into()))
    }

    pub fn forget(&self, repo: &Repo, ids: &[String], stop: &Stop) -> Result {
        // The command would have another meaning without any.
        let ids: Vec<_> = ids.iter().filter(|i| is_id(i)).collect();
        for some in ids.chunks(100) {
            let mut args = words(&["forget", "--retry-lock", "2m"]);
            args.extend(some.iter().map(|i| OsString::from(i.as_str())));
            self.all(repo, args, stop, true)?;
        }
        Ok(())
    }

    /// Free the space of what no snapshot has any more. If there is little space, nothing is written anew for that.
    pub fn prune(&self, repo: &Repo, is_full: bool, stop: &Stop) -> Result {
        let mut args = words(&["prune", "--retry-lock", "2m"]);
        args.extend(match is_full {
            true => words(&["--max-unused", "unlimited", "--max-repack-size", "0"]),
            false => words(&["--max-unused", "10%", "--max-repack-size", "2G"]),
        });
        self.all(repo, args, stop, true).map(drop)
    }

    /// `is_reading` also reads a small part of the data.
    pub fn check(&self, repo: &Repo, is_reading: bool, stop: &Stop) -> Result {
        let mut args = words(&["check", "--retry-lock", "2m"]);
        if is_reading {
            args.push("--read-data-subset=64M".into());
        }
        self.all(repo, args, stop, true).map(drop)
    }

    /// Save what is left of damaged packs, and take what is lost out of the snapshots.
    pub fn repair(&self, repo: &Repo, packs: &[String], stop: &Stop) -> Result {
        let packs: Vec<_> = packs.iter().filter(|p| is_id(p)).take(1000).collect();
        if !packs.is_empty() {
            let mut args = words(&["repair", "packs"]);
            args.extend(packs.iter().map(|p| OsString::from(p.as_str())));
            self.all(repo, args, stop, true)?;
        }
        self.all(repo, words(&["repair", "index"]), stop, true)?;
        self.all(
            repo,
            words(&["repair", "snapshots", "--forget"]),
            stop,
            true,
        )?;
        Ok(())
    }

    /// What is in a folder of a snapshot
    pub fn list(
        &self,
        repo: &Repo,
        snapshot: &str,
        folder: &str,
        stop: &Stop,
    ) -> Result<Vec<Node>> {
        if !is_id(snapshot) {
            return Err(Trouble::Gone);
        }
        let mut nodes = Vec::new();
        let mut is_there = folder == "/";
        let args = words(&["ls", snapshot, folder]);
        let outcome = self.run(repo, args, stop, false, |line| {
            let Some(node) = read::node(line) else {
                return;
            };
            is_there |= node.path == folder;
            let inside = node.path.rsplit_once('/').map(|(above, _)| above);
            // The folders above it are there, too.
            if inside == Some(folder.trim_end_matches('/')) && node.path != folder {
                nodes.push(node);
            }
        })?;
        outcome.check()?;
        match is_there {
            true => Ok(nodes),
            false => Err(Trouble::Gone),
        }
    }

    /// What was at the paths that fit a pattern, in each snapshot that has some
    pub fn search(
        &self,
        repo: &Repo,
        host: &str,
        pattern: &str,
        stop: &Stop,
    ) -> Result<Vec<(String, Vec<Node>)>> {
        let args = words(&["find", "--host", host, pattern]);
        let text = self.all(repo, args, stop, false)?;
        read::matches(&text).ok_or_else(|| Trouble::Failed("its answer can’t be read".into()))
    }

    /// Restore one thing of a folder, or with an empty name all that is in it, into a folder that is empty.
    pub fn restore(
        &self,
        repo: &Repo,
        from: (&str, &str, &str),
        to: &Path,
        stop: &Stop,
        mut progress: impl FnMut(Progress),
    ) -> Result<Restored> {
        let (snapshot, folder, name) = from;
        if !is_id(snapshot) {
            return Err(Trouble::Gone);
        }
        let mut args = words(&["restore", &format!("{snapshot}:{folder}"), "--target"]);
        args.push(to.into());
        if !name.is_empty() {
            args.extend(words(&["--include", &format!("/{}", escape(name))]));
        }
        let mut restored = None;
        let outcome = self.run(repo, args, stop, false, |line| match read::restore(line) {
            Some(read::Back::Progress(now)) => progress(now),
            Some(read::Back::Restored(all)) => restored = Some(all),
            None => {}
        })?;
        // Some of it could still be restored, which is better than nothing. People are told about the rest.
        if outcome.count == 0 {
            outcome.check()?;
        }
        let mut restored = restored.unwrap_or_default();
        restored.problems = outcome.count;
        Ok(restored)
    }
}

/// Nothing else gets to restic, such as variables that say what to do.
fn environment(cache: &Path) -> Vec<(OsString, OsString)> {
    let mut all = vec![
        ("HOME".into(), folders::home().into()),
        ("TMPDIR".into(), cache.join("tmp").into()),
        ("RESTIC_CACHE_DIR".into(), cache.join("restic").into()),
        ("RESTIC_PROGRESS_FPS".into(), "2".into()),
        // It needs less memory that way.
        ("GOMAXPROCS".into(), "2".into()),
    ];
    let path = std::env::var_os("PATH");
    all.extend(path.map(|p| (OsStr::new("PATH").to_owned(), p)));
    all
}

/// For a call that nobody stops
pub fn unstoppable() -> Stop {
    Arc::new(AtomicBool::new(false))
}

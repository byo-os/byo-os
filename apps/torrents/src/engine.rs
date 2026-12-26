//! Runs a Transmission of our own, and does what the window wants from it, in a thread. It has its own folder, port and
//! password, so one that somebody runs for something else is never touched.

use std::collections::{HashMap, HashSet};
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::net::TcpListener;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Value, json};

use crate::model::{DETAILS, Details, FIELDS, Torrent, is_hash};
use crate::names;
use crate::options::Options;
use crate::rpc::{Client, Error, USER};
use crate::source::{New, Source};
use crate::trash;

const PROGRAM: &str = "transmission-daemon";

/// How long it may take until it answers, and until it has ended
const START: Duration = Duration::from_secs(20);
const END: Duration = Duration::from_secs(10);

/// How often it is asked what is going on, if something is, and if nothing is
const OFTEN: Duration = Duration::from_secs(1);
const RARELY: Duration = Duration::from_secs(5);

/// What the window wants
#[derive(Debug, Clone, PartialEq)]
pub enum Wish {
    Add {
        new: Box<New>,
        folder: PathBuf,
        /// Which files not to download
        unwanted: Vec<usize>,
        starts: bool,
    },
    Start(Vec<String>),
    /// Without waiting for others
    StartNow(Vec<String>),
    Stop(Vec<String>),
    /// Check what is on the disk.
    Check(Vec<String>),
    /// Ask the trackers for more people.
    Announce(Vec<String>),
    Queue(String, Place),
    Remove {
        hash: String,
        with_files: bool,
    },
    Files {
        hash: String,
        files: Vec<usize>,
        is_wanted: bool,
    },
    /// This one is looked at.
    Look(Option<String>),
    Set(Options),
    /// It may be installed now.
    Again,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    First,
    Up,
    Down,
    Last,
}

/// What it says about that
#[derive(Debug, Clone, PartialEq)]
pub enum Said {
    /// Transmission isn't installed.
    Missing,
    /// It doesn't start, or has ended by itself.
    Failed(String),
    Started,
    List(Vec<Torrent>),
    Details(Box<Details>),
    Added {
        hash: String,
        name: String,
        is_new: bool,
    },
    /// Something didn't work.
    Error(String),
    Ended,
}

/// Where programs are that aren't in the `PATH` of a desktop
const FOLDERS: [&str; 7] = [
    "/usr/bin",
    "/usr/sbin",
    "/usr/local/bin",
    "/usr/local/sbin",
    "/opt/homebrew/bin",
    "/opt/local/bin",
    "/home/linuxbrew/.linuxbrew/bin",
];

fn find() -> Option<PathBuf> {
    let paths = std::env::var_os("PATH").unwrap_or_default();
    let paths: Vec<_> = std::env::split_paths(&paths).collect();
    let all = paths.into_iter().chain(FOLDERS.map(PathBuf::from));
    all.filter(|p| p.is_absolute())
        .map(|p| p.join(PROGRAM))
        .find(|p| p.is_file())
}

/// How to install it here: a command, and what else there is to know
pub fn how_to_install() -> (&'static str, &'static str) {
    if cfg!(target_os = "macos") {
        return ("brew install transmission-cli", "This needs Homebrew.");
    }
    how_on(&fs::read_to_string("/etc/os-release").unwrap_or_default())
}

fn how_on(release: &str) -> (&'static str, &'static str) {
    let get = |key: &str| {
        let line = release.lines().find_map(|l| l.strip_prefix(key));
        line.and_then(|l| l.strip_prefix('='))
            .unwrap_or_default()
            .trim_matches('"')
    };
    let mut names = get("ID").split(' ').chain(get("ID_LIKE").split(' '));
    let known = names.find_map(|name| match name {
        "debian" | "ubuntu" => Some((
            "sudo apt install transmission-daemon",
            "This also starts one for the whole computer, which isn’t used here. To turn that off: \
             sudo systemctl disable --now transmission-daemon",
        )),
        "fedora" | "rhel" => Some(("sudo dnf install transmission-daemon", "")),
        "arch" => Some(("sudo pacman -S transmission-cli", "")),
        "suse" | "opensuse" => Some(("sudo zypper install transmission-daemon", "")),
        "alpine" => Some(("sudo apk add transmission-daemon", "")),
        "nixos" => Some(("nix profile install nixpkgs#transmission_4", "")),
        _ => None,
    });
    known.unwrap_or((
        "transmission-daemon",
        "Install the package with this program, which is called that or “transmission-cli”.",
    ))
}

/// What Transmission reads when it starts. Newer versions write the names with other lines in them, and read both.
fn settings(options: &Options, port: u16, password: &str) -> Value {
    let own = json!({
        "rpc-enabled": true,
        "rpc-bind-address": "127.0.0.1",
        "rpc-port": port,
        "rpc-url": "/transmission/",
        "rpc-authentication-required": true,
        "rpc-username": USER,
        "rpc-password": password,
        "rpc-whitelist-enabled": true,
        "rpc-whitelist": "127.0.0.1",
        "rpc-host-whitelist-enabled": true,
        // Another one can have the usual port.
        "peer-port-random-on-start": true,
        "incomplete-dir-enabled": false,
        "rename-partial-files": true,
        // Nothing in our folder starts programs, or adds torrents by itself.
        "watch-dir-enabled": false,
        "script-torrent-added-enabled": false,
        "script-torrent-done-enabled": false,
        "script-torrent-done-seeding-enabled": false,
        "blocklist-enabled": false,
        "message-level": 2,
    });
    let own = own.as_object().cloned().unwrap_or_default();
    let more = options.to_file().as_object().cloned().unwrap_or_default();
    let mut all = serde_json::Map::new();
    for (key, value) in own.into_iter().chain(more) {
        all.insert(key.replace('-', "_"), value.clone());
        all.insert(key, value);
    }
    Value::Object(all)
}

/// Nobody else may read these files. They are either complete or not there.
fn write(path: &Path, value: &Value) -> io::Result<()> {
    let new = path.with_extension("new");
    let _ = fs::remove_file(&new);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&new)?;
    file.write_all(format!("{value:#}\n").as_bytes())?;
    file.sync_all()?;
    fs::rename(new, path)
}

fn password() -> io::Result<String> {
    let mut bytes = [0; 32];
    fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    // One that starts with a brace would be taken for a hash.
    Ok(format!("p{}", BASE64.encode(bytes)))
}

fn free_port() -> io::Result<u16> {
    Ok(TcpListener::bind("127.0.0.1:0")?.local_addr()?.port())
}

/// One that runs
struct Daemon {
    client: Client,
    /// `None` if it is from before a crash of ours
    child: Option<Child>,
}

impl Daemon {
    fn start(program: &Path, folder: &Path, options: &Options) -> io::Result<Self> {
        if let Some(old) = Self::left_over(folder) {
            return Ok(old);
        }
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(folder)?;
        // Someone else can take the port before it does.
        Self::start_new(program, folder, options)
            .or_else(|_| Self::start_new(program, folder, options))
    }

    /// Ours has crashed, but Transmission still runs. Only that knows this password.
    fn left_over(folder: &Path) -> Option<Self> {
        let run = fs::read(folder.join("run.json")).ok()?;
        let run: Value = serde_json::from_slice(&run).ok()?;
        let port = u16::try_from(run["port"].as_u64()?).ok()?;
        let mut client = Client::new(port, run["password"].as_str()?);
        client
            .call("session-get", json!({ "fields": ["version"] }))
            .ok()?;
        Some(Self {
            client,
            child: None,
        })
    }

    fn start_new(program: &Path, folder: &Path, options: &Options) -> io::Result<Self> {
        let (port, password) = (free_port()?, password()?);
        write(
            &folder.join("settings.json"),
            &settings(options, port, &password),
        )?;
        let run = json!({ "port": port, "password": password });
        write(&folder.join("run.json"), &run)?;
        let log_path = folder.join("log");
        let log = fs::File::create(&log_path)?;
        let mut child = Command::new(program)
            .arg("--foreground")
            .arg("--config-dir")
            .arg(folder)
            .args(["--rpc-bind-address", "127.0.0.1", "--auth"])
            .current_dir(folder)
            // Our stdout is for the desktop.
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()?;
        let mut client = Client::new(port, &password);
        let end = Instant::now() + START;
        loop {
            std::thread::sleep(Duration::from_millis(100));
            if client
                .call("session-get", json!({ "fields": ["version"] }))
                .is_ok()
            {
                return Ok(Self {
                    client,
                    child: Some(child),
                });
            }
            let has_ended = child.try_wait()?.is_some();
            if has_ended || Instant::now() > end {
                let _ = child.kill();
                let _ = child.wait();
                let log = fs::read(&log_path).unwrap_or_default();
                let log = String::from_utf8_lossy(&log);
                let last = log.lines().rfind(|l| !l.trim().is_empty());
                let last = last.unwrap_or("It didn’t say why.");
                return Err(io::Error::other(last.to_owned()));
            }
        }
    }

    fn end(mut self, folder: &Path) {
        let _ = self.client.call("session-close", json!({}));
        let end = Instant::now() + END;
        // It says goodbye to the trackers, and saves how far it is.
        while let Some(child) = &mut self.child {
            if !matches!(child.try_wait(), Ok(None)) {
                break;
            }
            if Instant::now() > end {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = fs::remove_file(folder.join("run.json"));
    }
}

/// What the thread does until the window ends
pub fn run(folder: &Path, mut options: Options, wishes: &Receiver<Wish>, say: impl Fn(Said)) {
    // What was wanted before it runs
    let mut early = Vec::new();
    loop {
        let result = match find() {
            None => Err(Said::Missing),
            Some(program) => Daemon::start(&program, folder, &options)
                .map_err(|e| Said::Failed(format!("Transmission doesn’t start: {e}"))),
        };
        let why = match result {
            Ok(daemon) => {
                let worker = Worker::new(daemon.client, &say);
                match worker.work(options.clone(), std::mem::take(&mut early), wishes) {
                    Outcome::End(client) => {
                        let child = daemon.child;
                        Daemon { client, child }.end(folder);
                        return say(Said::Ended);
                    }
                    Outcome::Gone(why, new) => {
                        options = new;
                        if let Some(mut child) = daemon.child {
                            let _ = child.kill();
                            let _ = child.wait();
                        }
                        Said::Failed(why)
                    }
                }
            }
            Err(why) => why,
        };
        say(why);
        loop {
            match wishes.recv() {
                Ok(Wish::Again) => break,
                Ok(Wish::End) | Err(_) => return say(Said::Ended),
                Ok(Wish::Set(new)) => options = new,
                Ok(wish @ Wish::Add { .. }) => early.push(wish),
                Ok(_) => {}
            }
        }
    }
}

enum Outcome {
    End(Client),
    Gone(String, Options),
}

struct Worker<'a, F> {
    client: Client,
    say: &'a F,
    looks_at: Option<String>,
    /// Their names of files were read, and are fine
    checked: HashSet<String>,
    /// How often in a row it hasn't answered
    misses: u32,
}

impl<'a, F: Fn(Said)> Worker<'a, F> {
    fn new(client: Client, say: &'a F) -> Self {
        Self {
            client,
            say,
            looks_at: None,
            checked: HashSet::new(),
            misses: 0,
        }
    }

    fn work(mut self, mut options: Options, early: Vec<Wish>, wishes: &Receiver<Wish>) -> Outcome {
        self.check(|w| w.call("session-set", options.to_session()));
        (self.say)(Said::Started);
        for wish in early {
            self.check(|w| w.wish(wish));
        }
        loop {
            let wait = match self.look() {
                Ok(is_busy) => {
                    self.misses = 0;
                    if is_busy { OFTEN } else { RARELY }
                }
                Err(Error::Refused(why)) => {
                    (self.say)(Said::Error(why));
                    RARELY
                }
                // It can be busy with a slow disk.
                Err(Error::Gone(_)) if self.misses < 3 => {
                    self.misses += 1;
                    OFTEN
                }
                Err(Error::Gone(_)) => {
                    return Outcome::Gone("Transmission has ended.".to_owned(), options);
                }
            };
            let wish = match wishes.recv_timeout(wait) {
                Ok(wish) => wish,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return Outcome::End(self.client),
            };
            match wish {
                Wish::End => return Outcome::End(self.client),
                Wish::Set(new) => {
                    self.check(|w| w.call("session-set", new.to_session()));
                    options = new;
                }
                wish => self.check(|w| w.wish(wish)),
            }
        }
    }

    fn call(&mut self, method: &str, arguments: Value) -> Result<(), Error> {
        self.client.call(method, arguments).map(drop)
    }

    fn check(&mut self, f: impl FnOnce(&mut Self) -> Result<(), Error>) {
        if let Err(e) = f(self) {
            (self.say)(Said::Error(e.to_string()));
        }
    }

    fn get(&mut self, fields: &[&str], hashes: Option<&[String]>) -> Result<Vec<Value>, Error> {
        let mut arguments = json!({ "fields": fields });
        if let Some(hashes) = hashes {
            arguments["ids"] = json!(hashes);
        }
        let mut answer = self.client.call("torrent-get", arguments)?;
        match answer["torrents"].take() {
            Value::Array(all) => Ok(all),
            _ => Ok(Vec::new()),
        }
    }

    /// See what is going on. Returns whether that changes all the time.
    fn look(&mut self) -> Result<bool, Error> {
        let all = self.get(&FIELDS, None)?;
        let mut all: Vec<_> = all.iter().filter_map(Torrent::read).collect();
        self.check_names(&all)?;
        all.sort_by_key(|t| t.queue);
        let is_busy = all.iter().any(Torrent::is_active);
        (self.say)(Said::List(all));
        if let Some(hash) = self.looks_at.clone() {
            let found = self.get(&DETAILS, Some(&[hash]))?;
            if let Some(details) = found.first().and_then(Details::read) {
                (self.say)(Said::Details(Box::new(details)));
            }
        }
        Ok(is_busy)
    }

    /// Links say which files there are only once others have sent it, so it is looked at then.
    fn check_names(&mut self, all: &[Torrent]) -> Result<(), Error> {
        let is_new = |t: &&Torrent| t.has_files() && !self.checked.contains(&t.hash);
        let new = all.iter().filter(is_new);
        let new: HashMap<_, _> = new.map(|t| (t.hash.clone(), t)).collect();
        if new.is_empty() {
            return Ok(());
        }
        let hashes: Vec<_> = new.keys().cloned().collect();
        for value in self.get(&["hashString", "files"], Some(&hashes))? {
            let Some(details) = Details::read(&value) else {
                continue;
            };
            let Some(torrent) = new.get(&details.hash) else {
                continue;
            };
            if details.files.iter().all(|f| names::is_safe(&f.name)) {
                self.checked.insert(details.hash);
            } else if torrent.is_active() {
                self.call("torrent-stop", json!({ "ids": [details.hash] }))?;
                (self.say)(Said::Error(format!(
                    "“{}” was stopped, as it has names of files that would lead out of its folder.",
                    names::shown(&torrent.name)
                )));
            }
        }
        Ok(())
    }

    fn wish(&mut self, wish: Wish) -> Result<(), Error> {
        let ids = |hashes: Vec<String>| json!({ "ids": hashes });
        match wish {
            Wish::Add {
                new,
                folder,
                unwanted,
                starts,
            } => self.add(*new, &folder, &unwanted, starts),
            Wish::Start(hashes) => self.call("torrent-start", ids(hashes)),
            Wish::StartNow(hashes) => self.call("torrent-start-now", ids(hashes)),
            Wish::Stop(hashes) => self.call("torrent-stop", ids(hashes)),
            Wish::Check(hashes) => self.call("torrent-verify", ids(hashes)),
            Wish::Announce(hashes) => self.call("torrent-reannounce", ids(hashes)),
            Wish::Queue(hash, place) => {
                let method = match place {
                    Place::First => "queue-move-top",
                    Place::Up => "queue-move-up",
                    Place::Down => "queue-move-down",
                    Place::Last => "queue-move-bottom",
                };
                self.call(method, ids(vec![hash]))
            }
            Wish::Remove { hash, with_files } => self.remove(hash, with_files),
            // An empty list would mean all of them.
            Wish::Files { files, .. } if files.is_empty() => Ok(()),
            Wish::Files {
                hash,
                files,
                is_wanted,
            } => {
                let key = if is_wanted {
                    "files-wanted"
                } else {
                    "files-unwanted"
                };
                self.call("torrent-set", json!({ "ids": [hash], key: files }))
            }
            Wish::Look(hash) => {
                self.looks_at = hash;
                Ok(())
            }
            Wish::Set(_) | Wish::Again | Wish::End => Ok(()),
        }
    }

    fn add(
        &mut self,
        new: New,
        folder: &Path,
        unwanted: &[usize],
        starts: bool,
    ) -> Result<(), Error> {
        let mut arguments = json!({
            "download-dir": folder.to_string_lossy(),
            "paused": !starts,
        });
        match &new.source {
            Source::File(data) => arguments["metainfo"] = json!(BASE64.encode(data)),
            Source::Magnet(link) => arguments["filename"] = json!(link),
        }
        if !unwanted.is_empty() {
            arguments["files-unwanted"] = json!(unwanted);
        }
        let answer = self.client.call("torrent-add", arguments)?;
        let (torrent, is_new) = match &answer["torrent-added"] {
            Value::Null => (&answer["torrent-duplicate"], false),
            added => (added, true),
        };
        let hash = torrent["hashString"].as_str().unwrap_or_default();
        let hash = hash.to_ascii_lowercase();
        if is_hash(&hash) {
            let name = new.name;
            (self.say)(Said::Added { hash, name, is_new });
        }
        Ok(())
    }

    fn remove(&mut self, hash: String, with_files: bool) -> Result<(), Error> {
        let ids = json!({ "ids": [hash] });
        let mut files = Vec::new();
        let mut folder = PathBuf::new();
        if with_files {
            // What it still has in memory is written then.
            self.call("torrent-stop", ids.clone())?;
            let found = self.get(
                &["hashString", "files", "downloadDir"],
                Some(&[hash.clone()]),
            )?;
            if let Some(found) = found.first() {
                folder = found["downloadDir"].as_str().unwrap_or_default().into();
                let details = Details::read(found).unwrap_or_default();
                files = details.files.into_iter().map(|f| f.name).collect();
            }
        }
        // It would delete files for good.
        let mut arguments = ids;
        arguments["delete-local-data"] = json!(false);
        self.call("torrent-remove", arguments)?;
        self.checked.remove(&hash);
        if self.looks_at.as_ref() == Some(&hash) {
            self.looks_at = None;
        }
        if files.is_empty() {
            return Ok(());
        }
        // The answer comes before it has closed them.
        std::thread::sleep(Duration::from_millis(500));
        for path in names::what_to_trash(&folder, &files) {
            if let Err(e) = trash::put(&path) {
                let path = names::shown(&path.to_string_lossy());
                let text = format!("“{path}” couldn’t be moved to the trash: {e}");
                (self.say)(Said::Error(text));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_settings() {
        let all = settings(&Options::default(), 1234, "pabc");
        for key in ["rpc-port", "rpc_port"] {
            assert_eq!(all[key], 1234);
        }
        assert_eq!(all["rpc-bind-address"], "127.0.0.1");
        assert_eq!(all["rpc_authentication_required"], true);
        assert_eq!(all["ratio_limit"], 2.0);
        assert_eq!(all["script-torrent-done-enabled"], false);
        let (one, two) = (password().unwrap(), password().unwrap());
        assert!(one != two && one.len() > 40);
    }

    #[test]
    fn only_we_can_read_the_password() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = std::env::temp_dir().join(format!("byo-torrents-run-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("run.json");
        write(&path, &json!({ "port": 1 })).unwrap();
        write(&path, &json!({ "port": 2, "password": "x" })).unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        // Nothing answers there.
        assert!(Daemon::left_over(&folder).is_none());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn installing_it() {
        let ubuntu = "NAME=\"Ubuntu\"\nID=ubuntu\nID_LIKE=debian\n";
        assert!(how_on(ubuntu).0.starts_with("sudo apt"));
        let suse = "ID=\"opensuse-tumbleweed\"\nID_LIKE=\"opensuse suse\"";
        assert!(how_on(suse).0.starts_with("sudo zypper"));
        assert_eq!(how_on("").0, "transmission-daemon");
    }
}

//! Starting and ending our Syncthings.

use std::io::{self, BufRead as _, BufReader};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use std::{fs, thread};

use byo_kit::files::store;
use byo_kit::folders::make_private;

use super::rest::Rest;
use super::{Which, config_xml, is_syncthing_id};

/// From this version on, others only get what is theirs: before, a peer could ask for parts of files of other folders.
pub const NEEDED: Version = Version(2, 2, 0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u32, pub u32, pub u32);

impl Version {
    /// From what `syncthing --version` says, such as `syncthing v1.27.2-ds1 "Gold Grasshopper" …`
    pub fn parse(text: &str) -> Option<Self> {
        let word = text.split_whitespace().nth(1)?.strip_prefix('v')?;
        let word = word.split(['-', '+']).next()?;
        let mut numbers = word.split('.').map(str::parse);
        let mut next = || numbers.next()?.ok();
        Some(Self(next()?, next()?, next()?))
    }

    fn is_new(self) -> bool {
        self >= Self(2, 0, 0)
    }
}

/// The program, and its version
#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub path: PathBuf,
    pub version: Version,
}

impl Program {
    pub fn find() -> Option<Self> {
        let path = byo_kit::component::program("syncthing")?;
        let text = byo_kit::programs::ask(
            Command::new(&path).arg("--version"),
            Duration::from_secs(10),
        )?;
        let version = Version::parse(&text)?;
        Some(Self { path, version })
    }

    /// Folders of others need a version that keeps them apart.
    pub fn is_enough(&self, which: Which) -> bool {
        which == Which::Own || self.version >= NEEDED
    }
}

/// One that runs
pub struct Running {
    child: Child,
    pub rest: Rest,
    /// Its ID, which others need to know it
    pub id: String,
    /// Where it waits for connections, on this computer only
    pub port: u16,
}

fn free_port() -> io::Result<u16> {
    // Someone else could take it until Syncthing does. Then it doesn't start, and the next try has another one.
    Ok(TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port())
}

fn new_key() -> String {
    byo_transfer::door::new_id()
}

/// The folder for sockets, whose paths can't be long
fn sockets() -> io::Result<PathBuf> {
    let own = std::env::var_os("XDG_RUNTIME_DIR").filter(|p| !p.is_empty());
    let folder = match own {
        Some(folder) => PathBuf::from(folder).join("byo-folders"),
        None => {
            let user = rustix::process::getuid().as_raw();
            PathBuf::from(format!("/tmp/byo-folders-{user}"))
        }
    };
    make_private(&folder)?;
    let facts = fs::symlink_metadata(&folder)?;
    use std::os::unix::fs::MetadataExt as _;
    // In a folder that is for everyone, someone else could have made it.
    match facts.is_dir() && facts.uid() == rustix::process::getuid().as_raw() {
        true => Ok(folder),
        false => Err(io::Error::other(
            "the folder for sockets belongs to someone else",
        )),
    }
}

impl Running {
    /// Start it with all that it has in `home`. This takes a few seconds the first time.
    pub fn start(program: &Program, which: Which, home: &Path) -> io::Result<Self> {
        let is_new = program.version.is_new();
        make_private(home)?;
        let config = home.join("config.xml");
        if !config.exists() {
            let mut generate = Command::new(&program.path);
            generate
                .arg("generate")
                .arg(format!("--home={}", home.display()));
            match is_new {
                true => generate.arg("--no-port-probing"),
                false => generate.args(["--no-default-folder", "--skip-port-probing"]),
            };
            let done = byo_kit::programs::run(&mut generate, Duration::from_secs(60))?;
            if !done.is_right() {
                let why = done.problem().unwrap_or("no reason").to_owned();
                return Err(io::Error::other(why));
            }
        }
        // Sockets of tests must not meet those of the desktop.
        let name = byo_transfer::door::key_of(&[&home.to_string_lossy()]);
        let socket = sockets()?.join(format!("{}-{}", which.word(), &name[..8]));
        let text = fs::read_to_string(&config)?;
        if let Some(key) = key_in(&text) {
            end_old(&Rest {
                socket: socket.clone(),
                key,
            });
        }
        let (port, key) = (free_port()?, new_key());
        store(&config, config_xml::edit(&text, port, &key)?)?;
        let _ = fs::remove_file(&socket);
        let mut command = Command::new(&program.path);
        command
            .arg("serve")
            .arg(format!("--home={}", home.display()));
        command.arg(format!("--gui-address=unix://{}", socket.display()));
        command.args(["--no-browser", "--no-restart"]);
        match is_new {
            true => command.args(["--log-file=-", "--db-delete-retention-interval=17520h"]),
            false => command.args(["--logfile=-", "--no-default-folder"]),
        };
        command.env("STNOUPGRADE", "1");
        for name in [
            "ALL_PROXY",
            "all_proxy",
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "STTRACE",
        ] {
            command.env_remove(name);
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command.spawn()?;
        if let Some(log) = child.stdout.take() {
            thread::spawn(move || {
                for line in BufReader::new(log).lines().map_while(Result::ok) {
                    let line = byo_kit::out::clean(&line, 300);
                    tracing::debug!("syncthing {}: {line}", which.word());
                }
            });
        }
        let mut new = Self {
            child,
            rest: Rest { socket, key },
            id: String::new(),
            port,
        };
        let begin = Instant::now();
        loop {
            if let Ok(status) = new.rest.get("/rest/system/status")
                && let Some(id) = status["myID"].as_str()
                && is_syncthing_id(id)
            {
                new.id = id.to_owned();
                return Ok(new);
            }
            if new.child.try_wait()?.is_some() {
                return Err(io::Error::other("it ended right after it was started"));
            }
            // Its database can be converted after an update, which takes long.
            if begin.elapsed() > Duration::from_secs(600) {
                return Err(io::ErrorKind::TimedOut.into());
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    pub fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for Running {
    /// It gets time to write what it knows.
    fn drop(&mut self) {
        let _ = self.rest.post("/rest/system/shutdown", None);
        let begin = Instant::now();
        while self.is_running() && begin.elapsed() < Duration::from_secs(10) {
            thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_file(&self.rest.socket);
    }
}

fn key_in(config: &str) -> Option<String> {
    let rest = config.split_once("<apikey>")?.1;
    Some(rest.split_once("</apikey>")?.0.to_owned())
}

/// If this daemon was killed, its Syncthing may still run. Two with the same database would ruin it.
fn end_old(old: &Rest) {
    if old.get("/rest/system/ping").is_err() {
        return;
    }
    let _ = old.post("/rest/system/shutdown", None);
    let begin = Instant::now();
    while old.get("/rest/system/ping").is_ok() && begin.elapsed() < Duration::from_secs(20) {
        thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        let of = |text| Version::parse(text);
        let old = of("syncthing v1.27.2-ds1 \"Gold Grasshopper\" (go1.22 linux-amd64)");
        assert_eq!(old, Some(Version(1, 27, 2)));
        assert_eq!(
            of("syncthing v2.2.1-rc.2 \"Hafnium\""),
            Some(Version(2, 2, 1))
        );
        assert!(old < Some(NEEDED) && Version(2, 10, 0) > NEEDED);
        assert_eq!(of("something else"), None);
        assert_eq!(
            key_in("<gui><apikey>abc</apikey></gui>").as_deref(),
            Some("abc")
        );
    }
}

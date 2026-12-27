//! How an engine is reached: at a socket here, or at one on another computer, which `ssh` brings here.

use std::fs::DirBuilder;
use std::io::{self, Read};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use crate::backend::{Error, Result};
use crate::http::Address;

/// How long `ssh` may take until the socket is there
const PATIENCE: Duration = Duration::from_secs(20);

/// Where the socket is on another computer, if nobody says it
const USUAL: &str = "/var/run/docker.sock";

/// Another computer, as in `ssh://ana@server:22/run/user/1000/docker.sock`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remote {
    pub host: String,
    user: String,
    port: Option<u16>,
    socket: String,
}

impl Remote {
    pub fn parse(url: &str) -> Option<Self> {
        let rest = url.strip_prefix("ssh://")?;
        let (place, path) = match rest.find('/') {
            Some(at) => rest.split_at(at),
            None => (rest, ""),
        };
        let (user, place) = place.rsplit_once('@').unwrap_or(("", place));
        let (host, port) = match place.rsplit_once(':') {
            Some((host, port)) if !host.contains(':') || host.ends_with(']') => {
                (host, Some(port.parse().ok()?))
            }
            _ => (place, None),
        };
        let host = host.trim_matches(['[', ']']);
        // Neither may be an option of `ssh`, nor anything that it does more with.
        let is_plain = |text: &str, more: &[u8]| {
            !text.starts_with('-')
                && text
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || more.contains(&b))
        };
        let is_right = !host.is_empty()
            && is_plain(host, b".-_:")
            && is_plain(user, b".-_")
            && is_plain(path, b".-_/");
        is_right.then(|| Self {
            host: host.to_owned(),
            user: user.to_owned(),
            port,
            socket: match path.trim_matches('/') {
                "" => USUAL.to_owned(),
                _ => path.to_owned(),
            },
        })
    }

    fn arguments(&self, socket: &Path) -> Vec<String> {
        let mut all: Vec<String> = [
            "-N",
            "-T",
            // Nobody could answer a question here.
            "-oBatchMode=yes",
            "-oExitOnForwardFailure=yes",
            "-oConnectTimeout=10",
            "-oServerAliveInterval=15",
        ]
        .map(str::to_owned)
        .into();
        all.push("-L".to_owned());
        all.push(format!("{}:{}", socket.display(), self.socket));
        if let Some(port) = self.port {
            all.extend(["-p".to_owned(), port.to_string()]);
        }
        if !self.user.is_empty() {
            all.extend(["-l".to_owned(), self.user.clone()]);
        }
        all.extend(["--".to_owned(), self.host.clone()]);
        all
    }
}

/// `ssh`, which passes on what goes to a socket here
pub struct Tunnel {
    child: Child,
    folder: PathBuf,
}

impl Tunnel {
    fn socket(&self) -> PathBuf {
        self.folder.join("s")
    }

    fn open(to: &Remote) -> Result<Self> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let place = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
        let place = place.filter(|p| p.is_dir());
        let place = place.unwrap_or_else(std::env::temp_dir);
        let folder = place.join(format!("byo-containers-{}-{count}", std::process::id()));
        // Nobody else may use the socket, or have put something there before.
        let made = DirBuilder::new().mode(0o700).create(&folder);
        made.map_err(|e| Error::new(format!("Couldn’t create a folder for the connection: {e}")))?;
        let child = Command::new("ssh")
            .args(to.arguments(&folder.join("s")))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn();
        let child = match child {
            Ok(child) => child,
            Err(e) => {
                let _ = std::fs::remove_dir(&folder);
                return Err(Error::new(format!("Couldn’t start ssh: {e}")));
            }
        };
        // From here on, all of it is removed if something is wrong.
        let mut tunnel = Self { child, folder };
        let start = Instant::now();
        while !tunnel.socket().exists() {
            if tunnel.has_ended() {
                let mut why = String::new();
                if let Some(errors) = tunnel.child.stderr.take() {
                    // What is there of it has to be enough.
                    let _ = errors.take(64 * 1024).read_to_string(&mut why);
                }
                let last = why.lines().map(str::trim).rfind(|l| !l.is_empty());
                let last = last.unwrap_or("The connection was closed.");
                return Err(Error::new(format!(
                    "Couldn’t connect to “{}”: {last}",
                    to.host
                )));
            }
            if start.elapsed() > PATIENCE {
                return Err(Error::new(format!("“{}” isn’t responding.", to.host)));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        // It could wait for someone to read this at some point.
        if let Some(mut errors) = tunnel.child.stderr.take() {
            std::thread::spawn(move || io::copy(&mut errors, &mut io::sink()));
        }
        Ok(tunnel)
    }

    fn has_ended(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        // It may have ended by itself.
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(self.socket());
        let _ = std::fs::remove_dir(&self.folder);
    }
}

pub enum Link {
    Here(Address),
    There(Remote, Mutex<Option<Tunnel>>),
}

impl Link {
    pub fn to(remote: Remote) -> Self {
        Self::There(remote, Mutex::new(None))
    }

    /// Where to connect to now. This can take a while the first time.
    pub fn address(&self) -> Result<Address> {
        match self {
            Self::Here(address) => Ok(address.clone()),
            Self::There(remote, tunnel) => {
                let mut tunnel = tunnel.lock().expect("nobody panics with it");
                if tunnel.as_mut().is_none_or(Tunnel::has_ended) {
                    // The old one goes first.
                    *tunnel = None;
                    *tunnel = Some(Tunnel::open(remote)?);
                }
                let path = tunnel.as_ref().map(Tunnel::socket);
                Ok(Address::Unix(path.unwrap_or_default()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_computers() {
        let remote = Remote::parse("ssh://ana@server.example:2222").unwrap();
        let arguments = remote.arguments(Path::new("/run/x/s"));
        let end = [
            "-L",
            "/run/x/s:/var/run/docker.sock",
            "-p",
            "2222",
            "-l",
            "ana",
            "--",
            "server.example",
        ];
        assert_eq!(arguments[arguments.len() - end.len()..], end);
        let remote = Remote::parse("ssh://box/run/user/1000/docker.sock").unwrap();
        assert_eq!(remote.socket, "/run/user/1000/docker.sock");
        assert_eq!((&*remote.host, &*remote.user), ("box", ""));
        assert_eq!(Remote::parse("ssh://[fe80::1]:22").unwrap().host, "fe80::1");
        for wrong in [
            "tcp://a",
            "ssh://",
            "ssh://-oProxyCommand=x",
            "ssh://-l@a",
            "ssh://a:b",
            "ssh://a/b:c",
        ] {
            assert_eq!(Remote::parse(wrong), None, "{wrong}");
        }
    }
}

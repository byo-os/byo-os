//! Where the service of OpenSnitch finds its window: a Unix socket that we listen at. Only root may talk to us there, as anyone else
//! could make up questions, and read which rules there are.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use byo_network_firewall::Status;

use crate::proto::{Rule, Wish};
use crate::snitch::{News, Snitch};

/// Its folder. It is there if it is installed.
const FOLDER: &str = "/etc/opensnitchd";
const CONFIG: &str = "/etc/opensnitchd/default-config.json";

/// Where it looks for its window if it has no other address
const SOCKET: &str = "/tmp/osui.sock";

/// How often to look whether it is there now
const EVERY: Duration = Duration::from_secs(10);

/// It answers at once, or it hangs.
const PATIENCE: Duration = Duration::from_secs(5);

pub enum Said {
    Status(Status),
    News(News),
}

/// What the main loop can do with it
pub trait Service {
    fn decide(&self, call: u32, rule: Option<&Rule>);
    /// Returns whether it could be sent.
    fn wish(&self, id: u64, wish: Wish, rule: &Rule) -> bool;
}

struct Link {
    snitch: Snitch,
    stream: UnixStream,
}

impl Link {
    fn flush(&mut self) -> bool {
        let data = self.snitch.output();
        let result = self.stream.write_all(&data);
        if let Err(e) = &result {
            tracing::warn!("OpenSnitch doesn't listen: {e}");
            // Whoever reads from it notices that.
            let _ = self.stream.shutdown(std::net::Shutdown::Both);
        }
        result.is_ok()
    }
}

/// The connection, while there is one
#[derive(Clone, Default)]
pub struct Shared(Arc<Mutex<Option<Link>>>);

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Option<Link>> {
        self.0.lock().expect("nobody panics with it")
    }
}

impl Service for Shared {
    fn decide(&self, call: u32, rule: Option<&Rule>) {
        if let Some(link) = &mut *self.lock() {
            link.snitch.decide(call, rule);
            link.flush();
        }
    }

    fn wish(&self, id: u64, wish: Wish, rule: &Rule) -> bool {
        match &mut *self.lock() {
            Some(link) => link.snitch.wish(id, wish, rule) && link.flush(),
            None => false,
        }
    }
}

/// Where the socket is, as the configuration says it. It is nothing for a window on another computer.
fn socket_in(config: &str) -> Option<PathBuf> {
    let config: serde_json::Value = serde_json::from_str(config).unwrap_or_default();
    let address = config.get("Server").and_then(|s| s.get("Address"));
    match address.and_then(|a| a.as_str()).unwrap_or_default() {
        "" => Some(SOCKET.into()),
        address => {
            let path = PathBuf::from(address.strip_prefix("unix://")?);
            path.is_absolute().then_some(path)
        }
    }
}

/// The socket that is waited at, which goes with the program
#[derive(Clone, Default)]
pub struct Place(Arc<Mutex<Option<PathBuf>>>);

impl Place {
    pub fn remove(&self) {
        let path = self.0.lock().expect("nobody panics with it").take();
        if let Some(path) = path {
            let _ = fs::remove_file(path);
        }
    }
}

/// Wait for the service, for as long as this runs. `tell` returns whether anyone still listens.
pub fn run(shared: &Shared, place: &Place, mut tell: impl FnMut(Said) -> bool) {
    let mut last = None;
    loop {
        let (status, listener) = look(place);
        if last != Some(status) {
            last = Some(status);
            if !tell(Said::Status(status)) {
                return;
            }
        }
        match listener {
            Some(listener) => {
                if !serve(&listener, shared, &mut tell) {
                    return;
                }
                last = None;
                place.remove();
                std::thread::sleep(EVERY);
            }
            None => std::thread::sleep(EVERY),
        }
    }
}

fn look(place: &Place) -> (Status, Option<UnixListener>) {
    if !Path::new(FOLDER).is_dir() {
        return (Status::Missing, None);
    }
    // Once it was changed, only root can read it.
    let config = fs::read_to_string(CONFIG).unwrap_or_default();
    let Some(path) = socket_in(&config) else {
        return (Status::Elsewhere, None);
    };
    match bind(&path) {
        Ok(listener) => {
            *place.0.lock().expect("nobody panics with it") = Some(path);
            (Status::Waits, Some(listener))
        }
        Err(e) => {
            tracing::debug!("can't listen at {}: {e}", path.display());
            (Status::Taken, None)
        }
    }
}

/// Listen there, if nobody else does. What is left of someone who doesn't any more is taken away, if that is possible.
fn bind(path: &Path) -> std::io::Result<UnixListener> {
    if let Ok(found) = fs::symlink_metadata(path) {
        let is_used = !found.file_type().is_socket()
            || !UnixStream::connect(path).is_err_and(|e| e.kind() == ErrorKind::ConnectionRefused);
        if is_used {
            return Err(ErrorKind::AddrInUse.into());
        }
        fs::remove_file(path)?;
    }
    let listener = UnixListener::bind(path)?;
    // Root doesn't need any permission. Others are sent away in any case.
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

/// One connection after the other, as there is only one service. Returns whether anyone still listens to us.
fn serve(listener: &UnixListener, shared: &Shared, tell: &mut impl FnMut(Said) -> bool) -> bool {
    for stream in listener.incoming() {
        let stream = match stream {
            Ok(stream) => stream,
            Err(e) => {
                tracing::warn!("nobody can connect: {e}");
                return true;
            }
        };
        if !is_root(&stream) {
            tracing::warn!("someone else than root wanted to be OpenSnitch");
            continue;
        }
        if let Err(e) = talk(stream, shared, tell) {
            tracing::info!("the connection to OpenSnitch has ended: {e}");
        }
        *shared.lock() = None;
        if !tell(Said::News(News::Gone)) {
            return false;
        }
    }
    true
}

fn talk(
    mut stream: UnixStream,
    shared: &Shared,
    tell: &mut impl FnMut(Said) -> bool,
) -> Result<(), String> {
    let text = |e: std::io::Error| e.to_string();
    let writer = stream.try_clone().map_err(text)?;
    writer.set_write_timeout(Some(PATIENCE)).map_err(text)?;
    *shared.lock() = Some(Link {
        snitch: Snitch::new(),
        stream: writer,
    });
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let count = match stream.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(count) => count,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(text(e)),
        };
        let news = {
            let mut link = shared.lock();
            let link = link.as_mut().ok_or("nobody has it")?;
            let news = link.snitch.receive(&buffer[..count]);
            if !link.flush() {
                return Ok(());
            }
            news.map_err(|e| e.0)?
        };
        for one in news {
            if !tell(Said::News(one)) {
                return Ok(());
            }
        }
    }
}

/// Whether the other side runs as root
#[cfg(target_os = "linux")]
fn is_root(stream: &UnixStream) -> bool {
    use std::os::fd::AsRawFd as _;
    let mut who = libc::ucred {
        pid: 0,
        uid: libc::uid_t::MAX,
        gid: 0,
    };
    let mut size = size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: `who` and `size` are there for the whole call, and `size` says how large `who` is.
    let result = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut who).cast(),
            &raw mut size,
        )
    };
    result == 0 && who.uid == 0
}

/// There is no OpenSnitch elsewhere.
#[cfg(not(target_os = "linux"))]
fn is_root(_: &UnixStream) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_the_socket_is() {
        let config = |address: &str| format!(r#"{{"Server": {{"Address": "{address}"}}}}"#);
        assert_eq!(socket_in(""), Some(SOCKET.into()));
        assert_eq!(socket_in("{}"), Some(SOCKET.into()));
        let own = config("unix:///run/user/1000/os.sock");
        assert_eq!(socket_in(&own), Some("/run/user/1000/os.sock".into()));
        assert_eq!(socket_in(&config("192.0.2.1:50051")), None);
        assert_eq!(socket_in(&config("unix://@abstract")), None);
    }

    #[test]
    fn only_free_sockets_are_taken() {
        let folder = std::env::temp_dir().join(format!("byo-nf-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("s");
        let first = bind(&path).unwrap();
        // Someone listens there.
        assert!(bind(&path).is_err());
        drop(first);
        // Only the file is left.
        drop(bind(&path).unwrap());
        // Other files stay as they are.
        let other = folder.join("file");
        fs::write(&other, "x").unwrap();
        assert!(bind(&other).is_err());
        assert_eq!(fs::read_to_string(&other).unwrap(), "x");
        fs::remove_dir_all(&folder).unwrap();
    }
}

//! Linked devices sign in on this computer: each stream gets an `sshd` of its own, started as the person who is logged in, so
//! nothing listens in the network, and nobody needs to be an administrator. `byo-devices` has already checked who is there and
//! whether that is allowed. The key is a second lock: it is only good for the device that has told us it.

use std::collections::HashMap;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use byo_kit::{component, files, folders, programs};
use byo_peers::{Peer, Stream};
use byo_remote_helper::system::{KILL, TERM, signal_group};
use byo_remote_helper::{folder, new_token};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use serde::{Deserialize, Serialize};

use crate::keys::{self, Welcome, is_key, is_user};
use crate::peers::is_device;
use crate::ssh::for_option;

/// So many keys of devices are kept, and so many connections can be there at once.
const MOST_KEYS: usize = 64;
const MOST: usize = 32;
const MOST_EACH: usize = 8;

/// How long it counts that `sshd` works, or that it doesn't
const GOOD: Duration = Duration::from_secs(600);
const BAD: Duration = Duration::from_secs(10);

/// How long `sshd` has to end by itself once the connection is gone
const GOODBYE: Duration = Duration::from_secs(5);

const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Fault {
    NoSshd,
    Broken,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Known {
    device: String,
    key: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    known: Vec<Known>,
}

pub struct Shell {
    /// What stays: our key, and those of devices
    state: PathBuf,
    /// What each `sshd` needs while it runs
    running: PathBuf,
    user: String,
    known: Mutex<Vec<Known>>,
    tested: Mutex<Option<(Instant, Option<Fault>)>>,
    places: Arc<Mutex<HashMap<String, usize>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// It is mostly where only administrators look.
fn sshd() -> Option<PathBuf> {
    component::system_program("sshd").or_else(|| component::program("sshd"))
}

/// Tells whoever signs in where our programs are. See `ssh.rs`.
pub const PROGRAMS: &str = "BYO_PROGRAMS";

/// What `sshd` is told. It has to be started with full paths.
fn config(
    host_key: &Path,
    authorized: &Path,
    user: &str,
    environment: &[(&str, String)],
) -> Option<String> {
    // Only one of the two can have `%` in it that means something.
    let host_key = for_option(host_key)?.replace("%%", "%");
    let mut text = format!(
        "HostKey {host_key}\n\
         AuthorizedKeysFile {}\n\
         AllowUsers {user}\n",
        for_option(authorized)?
    );
    text.push_str(
        "PubkeyAuthentication yes\n\
         AuthenticationMethods publickey\n\
         PasswordAuthentication no\n\
         KbdInteractiveAuthentication no\n\
         HostbasedAuthentication no\n\
         UsePAM no\n\
         StrictModes no\n\
         PermitUserRC no\n\
         PermitUserEnvironment no\n\
         PermitTunnel no\n\
         DisableForwarding yes\n\
         X11Forwarding no\n\
         PrintMotd no\n\
         UseDNS no\n\
         PidFile none\n\
         LoginGraceTime 30\n\
         MaxSessions 64\n\
         ClientAliveInterval 15\n\
         ClientAliveCountMax 8\n\
         AcceptEnv LANG LC_*\n\
         Subsystem sftp internal-sftp\n",
    );
    // Only the first `SetEnv` counts, so all has to be in one.
    let is_plain = |v: &str| !v.contains(|c: char| c.is_control() || "\"\\".contains(c));
    let all = environment.iter().filter(|(_, value)| is_plain(value));
    let all: Vec<String> = all
        .map(|(name, value)| format!("\"{name}={value}\""))
        .collect();
    if !all.is_empty() {
        text.push_str(&format!("SetEnv {}\n", all.join(" ")));
    }
    Some(text)
}

/// The only line of the file with keys. It is there as long as one stream, and nobody reaches into our network through this
/// computer with it, nor opens a port here.
fn authorized(key: &str) -> String {
    format!("restrict,pty {key}\n")
}

/// What programs there need to find those that run in the session
fn environment() -> Vec<(&'static str, String)> {
    let names = [
        "XDG_RUNTIME_DIR",
        "DBUS_SESSION_BUS_ADDRESS",
        // Which apps there are
        "XDG_DATA_DIRS",
    ];
    let known = names.into_iter();
    let known = known.filter_map(|name| Some((name, std::env::var(name).ok()?)));
    // Ours may be in a folder of their own, such as that of someone who has built them.
    let own = std::env::current_exe().ok();
    let own = own.and_then(|p| Some(p.parent()?.to_str()?.to_owned()));
    known.chain(own.map(|p| (PROGRAMS, p))).collect()
}

fn own_name() -> io::Result<String> {
    let done = programs::run(Command::new("id").arg("-un"), PATIENCE)?;
    let name = done.text().trim().to_owned();
    match done.is_right() && is_user(&name) {
        true => Ok(name),
        false => Err(io::Error::other("the name of the user can't be used")),
    }
}

/// A folder for one `sshd`, which goes with it
struct Folder(PathBuf);

impl Folder {
    fn new(parent: &Path) -> io::Result<Self> {
        let path = parent.join(new_token()?);
        folder::make(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Shell {
    /// `state` is a folder for what stays.
    pub fn new(state: &Path) -> io::Result<Self> {
        let running = folder::private("byo-shell")?;
        // Those that a crash has left. Nothing of us runs yet.
        for old in std::fs::read_dir(&running)?.flatten() {
            let _ = std::fs::remove_dir_all(old.path());
        }
        Self::in_folders(state, running)
    }

    fn in_folders(state: &Path, running: PathBuf) -> io::Result<Self> {
        folders::keep_private(state)?;
        let content = std::fs::read_to_string(state.join("devices.toml")).unwrap_or_default();
        let saved: Saved = toml::from_str(&content).unwrap_or_default();
        let mut known = saved.known;
        known.retain(|k| is_device(&k.device) && is_key(&k.key));
        known.truncate(MOST_KEYS);
        Ok(Self {
            state: state.to_owned(),
            running,
            user: own_name()?,
            known: Mutex::new(known),
            tested: Mutex::default(),
            places: Arc::default(),
        })
    }

    fn host_key(&self) -> PathBuf {
        self.state.join("host_ed25519")
    }

    /// Whether `sshd` is there and takes what we tell it. That can change with an update.
    fn test(&self) -> Option<Fault> {
        let mut tested = lock(&self.tested);
        if let Some((when, fault)) = *tested
            && when.elapsed() < if fault.is_none() { GOOD } else { BAD }
        {
            return fault;
        }
        let fault = match sshd() {
            None => Some(Fault::NoSshd),
            Some(program) => self.try_config(&program).err().map(|e| {
                tracing::error!("sshd doesn't work: {e}");
                Fault::Broken
            }),
        };
        *tested = Some((Instant::now(), fault));
        fault
    }

    fn try_config(&self, program: &Path) -> io::Result<()> {
        keys::own(&self.host_key())?;
        let folder = Folder::new(&self.running)?;
        let config = self.write_config(&folder, "")?;
        let mut command = Command::new(program);
        let done = programs::run(command.arg("-t").arg("-f").arg(config), PATIENCE)?;
        match done.is_right() {
            true => Ok(()),
            false => {
                let why = done.problem().unwrap_or("it doesn't say why").to_owned();
                Err(io::Error::other(why))
            }
        }
    }

    fn write_config(&self, folder: &Folder, keys: &str) -> io::Result<PathBuf> {
        let (config_file, keys_file) = (folder.0.join("config"), folder.0.join("keys"));
        files::store(&keys_file, keys)?;
        let config = config(&self.host_key(), &keys_file, &self.user, &environment());
        files::store(&config_file, config.ok_or(io::ErrorKind::InvalidInput)?)?;
        Ok(config_file)
    }

    /// A device tells us its key, and gets ours.
    pub fn welcome(&self, peer: &Peer, key: &str) -> Welcome {
        let fail = |word: &str| Welcome {
            error: word.into(),
            ..Welcome::default()
        };
        match self.test() {
            Some(Fault::NoSshd) => return fail("no-sshd"),
            Some(Fault::Broken) => return fail("broken"),
            None => {}
        }
        let host = self
            .remember(peer, key)
            .and_then(|()| keys::own(&self.host_key()));
        match host {
            Ok(host) => Welcome {
                ok: true,
                host,
                user: self.user.clone(),
                error: String::new(),
            },
            Err(e) => {
                tracing::error!("can't save the key of {}: {e}", peer.device);
                fail("broken")
            }
        }
    }

    fn remember(&self, peer: &Peer, key: &str) -> io::Result<()> {
        if !is_device(&peer.device) || !is_key(key) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let new = Known {
            device: peer.device.clone(),
            key: key.to_owned(),
        };
        let mut known = lock(&self.known);
        if known.contains(&new) {
            return Ok(());
        }
        known.retain(|k| k.device != new.device);
        // The one that hasn't come for the longest time goes.
        known.insert(0, new);
        known.truncate(MOST_KEYS);
        let saved = Saved {
            known: known.clone(),
        };
        let content = toml::to_string(&saved).map_err(io::Error::other)?;
        files::store(&self.state.join("devices.toml"), content)
    }

    /// Forget the keys of devices that aren't linked any more.
    pub fn keep(&self, is_linked: impl Fn(&str) -> bool) -> io::Result<()> {
        let mut known = lock(&self.known);
        let left: Vec<Known> = known
            .iter()
            .filter(|k| is_linked(&k.device))
            .cloned()
            .collect();
        if left.len() == known.len() {
            return Ok(());
        }
        let saved = Saved {
            known: left.clone(),
        };
        let content = toml::to_string(&saved).map_err(io::Error::other)?;
        // Even if it can't be saved, they don't count from now on.
        *known = left;
        files::store(&self.state.join("devices.toml"), content)
    }

    fn key_of(&self, device: &str) -> Option<String> {
        let known = lock(&self.known);
        let known = known.iter().find(|k| k.device == device)?;
        Some(known.key.clone())
    }

    /// Room for one more connection of a device, if there is any
    pub fn place(self: &Arc<Self>, device: &str) -> Option<Place> {
        let mut places = lock(&self.places);
        let its = places.get(device).copied().unwrap_or_default();
        if its >= MOST_EACH || places.values().sum::<usize>() >= MOST {
            return None;
        }
        places.insert(device.to_owned(), its + 1);
        Some(Place {
            shell: self.clone(),
            device: device.to_owned(),
        })
    }
}

/// One connection. Dropping it makes room for another one.
pub struct Place {
    shell: Arc<Shell>,
    device: String,
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut places = lock(&self.shell.places);
        match places.get_mut(&self.device) {
            Some(count) if *count > 1 => *count -= 1,
            _ => drop(places.remove(&self.device)),
        }
    }
}

impl Place {
    /// Have `sshd` answer until the stream ends, also if that is because someone has taken back what they allowed.
    pub fn run(self, stream: Stream) -> io::Result<()> {
        let peer = stream.peer().clone();
        let socket = stream.into_socket();
        let program = sshd().ok_or(io::ErrorKind::NotFound)?;
        // Without a key, it says no, which `ssh` understands.
        let key = self.shell.key_of(&peer.device);
        let keys = key.map_or_else(String::new, |key| authorized(&key));
        let folder = Folder::new(&self.shell.running)?;
        let config = self.shell.write_config(&folder, &keys)?;
        let log = folder.0.join("log");
        let mut child = {
            let (input, output) = (socket.try_clone()?, socket.try_clone()?);
            Command::new(program)
                .arg("-i")
                .arg("-f")
                .arg(config)
                .arg("-E")
                .arg(&log)
                .stdin(Stdio::from(OwnedFd::from(input)))
                .stdout(Stdio::from(OwnedFd::from(output)))
                .stderr(Stdio::null())
                .process_group(0)
                .spawn()?
        };
        let result = wait(&mut child, &socket);
        let _ = socket.shutdown(std::net::Shutdown::Both);
        let log = std::fs::read_to_string(&log).unwrap_or_default();
        if let Some(last) = log.lines().last() {
            tracing::info!("sshd for {}: {last}", peer.device);
        }
        result
    }
}

/// Wait until `sshd` has ended. Once the other side is gone, it doesn't have long for that.
fn wait(child: &mut Child, socket: &UnixStream) -> io::Result<()> {
    let mut gone: Option<Instant> = None;
    let mut was_told = false;
    loop {
        if child.try_wait()?.is_some() {
            return Ok(());
        }
        match gone {
            None if is_gone(socket) => gone = Some(Instant::now()),
            // `is_gone` has waited.
            None => {}
            Some(since) => {
                if since.elapsed() > GOODBYE * 2 {
                    signal_group(child.id(), KILL);
                    child.wait()?;
                    return Ok(());
                }
                if since.elapsed() > GOODBYE && !std::mem::replace(&mut was_told, true) {
                    signal_group(child.id(), TERM);
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

/// Look for a moment whether the other end has been closed. Only `sshd` reads what comes.
fn is_gone(socket: &UnixStream) -> bool {
    let moment = Timespec {
        tv_sec: 0,
        tv_nsec: 250_000_000,
    };
    // Nothing is asked for, but this is always told.
    let mut fds = [PollFd::new(socket, PollFlags::empty())];
    if poll(&mut fds, Some(&moment)).is_err() {
        std::thread::sleep(Duration::from_millis(250));
        return false;
    }
    fds[0].revents().intersects(PollFlags::HUP | PollFlags::ERR)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::tests::key;
    use byo_peers::testing::{Way, own_peer, pair};
    use std::io::{Read, Write};

    #[test]
    fn what_sshd_is_told() {
        let environment = [
            ("A", "b c".to_owned()),
            ("BAD", "x\"y".to_owned()),
            ("C", "d".into()),
        ];
        let text = config(
            Path::new("/home/ana/50% x/host"),
            Path::new("/run/50%/keys"),
            "ana",
            &environment,
        );
        let text = text.unwrap();
        for line in [
            "HostKey \"/home/ana/50% x/host\"",
            "AuthorizedKeysFile \"/run/50%%/keys\"",
            "AllowUsers ana",
            "PasswordAuthentication no",
            "UsePAM no",
            "SetEnv \"A=b c\" \"C=d\"",
        ] {
            assert!(text.lines().any(|l| l == line), "no {line} in {text}");
        }
        assert!(config(Path::new("/a\nb"), Path::new("/c"), "ana", &[]).is_none());
    }

    #[test]
    fn keys_are_only_good_for_one_stream() {
        assert_eq!(authorized(&key(1)), format!("restrict,pty {}\n", key(1)));
    }

    #[test]
    fn keys_go_with_their_device() {
        let (shell, home) = shell("keep");
        let (laptop, tv) = (own_peer("Laptop"), own_peer("TV"));
        shell.remember(&laptop, &key(1)).unwrap();
        shell.remember(&tv, &key(2)).unwrap();
        shell.keep(|device| device == tv.device).unwrap();
        assert_eq!(shell.key_of(&laptop.device), None);
        // Also after it has started again
        let again = Shell::in_folders(&home.join("state"), home.join("run")).unwrap();
        assert_eq!(again.key_of(&laptop.device), None);
        assert_eq!(again.key_of(&tv.device), Some(key(2)));
        std::fs::remove_dir_all(home).unwrap();
    }

    fn shell(name: &str) -> (Arc<Shell>, PathBuf) {
        // Paths of sockets and so on are short in here.
        let home = PathBuf::from(format!("/tmp/byo-shell-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        folder::make(&home).unwrap();
        folder::make(&home.join("run")).unwrap();
        let shell = Shell::in_folders(&home.join("state"), home.join("run")).unwrap();
        (Arc::new(shell), home)
    }

    #[test]
    fn keys_belong_to_one_device() {
        let (shell, home) = shell("keys");
        let (laptop, phone) = (own_peer("Laptop"), own_peer("Phone"));
        shell.remember(&laptop, &key(1)).unwrap();
        shell.remember(&phone, &key(2)).unwrap();
        shell.remember(&laptop, &key(3)).unwrap();
        let again = Shell::in_folders(&home.join("state"), home.join("run")).unwrap();
        for shell in [&*shell, &again] {
            assert_eq!(shell.key_of("laptop"), Some(key(3)));
            assert_eq!(shell.key_of("phone"), Some(key(2)));
            assert_eq!(shell.key_of("other"), None);
        }
        let odd = Peer {
            device: "../x".into(),
            ..Peer::default()
        };
        assert!(shell.remember(&odd, &key(1)).is_err());
        for number in 0..100 {
            let peer = own_peer(&format!("d{number}"));
            shell.remember(&peer, &key(number)).unwrap();
        }
        assert_eq!(lock(&shell.known).len(), MOST_KEYS);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn there_is_only_so_much_room() {
        let (shell, home) = shell("room");
        let mut all: Vec<Place> = (0..MOST_EACH).map(|_| shell.place("a").unwrap()).collect();
        assert!(shell.place("a").is_none());
        assert!(shell.place("b").is_some());
        all.pop();
        all.push(shell.place("a").unwrap());
        drop(all);
        assert!(lock(&shell.places).is_empty());
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn someone_who_is_gone() {
        let (a, b) = UnixStream::pair().unwrap();
        assert!(!is_gone(&a));
        drop(b);
        assert!(is_gone(&a));
    }

    /// Two pipes that `ssh` uses instead of a network, joined with a stream
    fn join(home: &Path, stream: Stream) -> String {
        let (to, from) = (home.join("to"), home.join("from"));
        for path in [&to, &from] {
            let _ = std::fs::remove_file(path);
            assert!(Command::new("mkfifo").arg(path).status().unwrap().success());
        }
        let command = format!("cat {} & exec cat > {}", from.display(), to.display());
        let mut writer = stream.try_clone().unwrap();
        std::thread::spawn(move || {
            let mut to = std::fs::File::open(to).unwrap();
            let _ = io::copy(&mut to, &mut writer);
            let _ = writer.shutdown(std::net::Shutdown::Write);
        });
        std::thread::spawn(move || {
            let mut stream = stream;
            let mut from = std::fs::OpenOptions::new().write(true).open(from).unwrap();
            let mut part = [0; 8192];
            // Each part has to go on at once.
            while let Ok(count @ 1..) = stream.read(&mut part) {
                if from.write_all(&part[..count]).is_err() {
                    return;
                }
            }
        });
        command
    }

    fn ssh(shell: &Shell, home: &Path, proxy: &str, identity: &Path, line: &str) -> Command {
        let files = keys::Files::new(home.join("client"));
        let host = keys::own(&shell.host_key()).unwrap();
        files.trust("there", &host).unwrap();
        let mut command = Command::new("ssh");
        command.args(["-F", "none", "-o", &format!("ProxyCommand={proxy}")]);
        command.args(["-o", "StrictHostKeyChecking=yes", "-o", "BatchMode=yes"]);
        let known = files.known_hosts("there");
        command.args(["-o", &format!("UserKnownHostsFile={}", known.display())]);
        command.args([
            "-o",
            "GlobalKnownHostsFile=none",
            "-o",
            "IdentitiesOnly=yes",
        ]);
        command.arg("-i").arg(identity);
        command.args(["-l", &shell.user, "-T", "--", "byo-there", line]);
        command
    }

    /// With the real `ssh` and `sshd`
    #[test]
    fn signing_in() {
        if sshd().is_none() || component::program("ssh").is_none() {
            return eprintln!("skipped: there is no sshd or ssh");
        }
        let (shell, home) = shell("real");
        let peer = own_peer("Here");
        let (good, bad) = (home.join("client/good"), home.join("client/bad"));
        let key = keys::own(&good).unwrap();
        keys::own(&bad).unwrap();
        let welcome = shell.welcome(&peer, &key);
        if welcome.error == "broken" {
            return eprintln!("skipped: sshd can't run here");
        }
        assert!(welcome.ok);
        let run = |identity: &Path| {
            // The side that serves sees `Here`.
            let (here, there, cable) = pair(&Way::default());
            let place = shell.place(&there.peer().device).unwrap();
            let served = std::thread::spawn(move || place.run(there));
            let proxy = join(&home, here);
            (
                ssh(&shell, &home, &proxy, identity, "echo $((6*7)); cat"),
                served,
                cable,
            )
        };
        let (mut command, served, _cable) = run(&good);
        let done = programs::run(&mut command, Duration::from_secs(20)).unwrap();
        assert_eq!(done.text(), "42\n", "{}", done.errors);
        served.join().unwrap().unwrap();
        // Another key doesn't open it.
        let (mut command, served, _cable) = run(&bad);
        let done = programs::run(&mut command, Duration::from_secs(20)).unwrap();
        assert!(!done.is_right() && done.text().is_empty());
        served.join().unwrap().unwrap();
        // If the stream ends, everything does.
        let (mut command, served, cable) = run(&good);
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut said = [0; 3];
        child
            .stdout
            .as_mut()
            .unwrap()
            .read_exact(&mut said)
            .unwrap();
        cable.cut();
        served.join().unwrap().unwrap();
        assert!(!child.wait().unwrap().success());
        assert_eq!(std::fs::read_dir(home.join("run")).unwrap().count(), 0);
        std::fs::remove_dir_all(home).unwrap();
    }
}

//! Starts a session that has no screen of its own. It is like any other one, with the same daemons, but its compositor only draws
//! for whoever is connected. It goes on until someone ends it.

use std::fs::File;
use std::io;
use std::os::fd::AsRawFd as _;
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use toml::{Table, Value};

use crate::places;
use byo_remote_frames::messages::Kind;

/// The first start can take long, as nothing is in memory yet.
const STARTING: Duration = Duration::from_secs(60);

/// What the process of ours is called there
const NAME: &str = "remote-screen";

/// Connect to the session, and start one if there is none and `may_start`. `starting` is called before that takes time.
pub fn connect(
    folder: &Path,
    may_start: bool,
    starting: impl FnOnce(),
) -> io::Result<Option<UnixStream>> {
    let path = places::socket(folder, Kind::Session);
    // If someone else starts it right now, this waits for them.
    let lock = File::create(folder.join("session.lock"))?;
    // SAFETY: The descriptor is open.
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX) } != 0 {
        return Err(io::Error::last_os_error());
    }
    if let Ok(stream) = UnixStream::connect(&path) {
        return Ok(Some(stream));
    }
    if !may_start {
        return Ok(None);
    }
    starting();
    let mut child = start(folder)?;
    let end = Instant::now() + STARTING;
    while Instant::now() < end {
        if let Ok(stream) = UnixStream::connect(&path) {
            return Ok(Some(stream));
        }
        if let Some(status) = child.try_wait()? {
            let log = folder.join("session.log");
            let what = format!("the session has ended: {status}, see {}", log.display());
            return Err(io::Error::other(what));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    // Nobody could ever see it.
    // SAFETY: It is a group of its own, and hasn't been waited for.
    unsafe { libc::killpg(child.id() as libc::pid_t, libc::SIGTERM) };
    Err(io::Error::other("the session took too long to start"))
}

fn start(folder: &Path) -> io::Result<std::process::Child> {
    let own = std::env::current_exe()?.canonicalize()?;
    let programs = own.parent().unwrap_or(Path::new("/"));
    let base = base(programs)
        .ok_or_else(|| io::Error::other("there is no system.toml. Is BYO/OS installed here?"))?;
    let text = std::fs::read_to_string(&base)?;
    let text = adapt(&text, programs, &own)
        .map_err(|e| io::Error::other(format!("{}: {e}", base.display())))?;
    let config = folder.join("session.toml");
    write(&config, &text)?;
    let log = File::options()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(folder.join("session.log"))?;

    let orchestrator = programs.join("byo-orchestrator");
    // A desktop of the same person may be open here as well, whose bus has the names already.
    let mut command = match byo_kit::component::program("dbus-run-session") {
        Some(bus) => {
            let mut command = Command::new(bus);
            command.arg("--").arg(&orchestrator);
            command
        }
        None => Command::new(&orchestrator),
    };
    let prefix = programs.parent().unwrap_or(programs);
    let assets = prefix.join("share/byo-os/assets");
    if assets.is_dir() && std::env::var_os("BYO_ASSETS").is_none() {
        command.env("BYO_ASSETS", assets);
    }
    let mut paths = vec![prefix.join("lib/byo-os/bin"), programs.to_owned()];
    paths.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    if let Ok(paths) = std::env::join_paths(paths) {
        command.env("PATH", paths);
    }
    for name in [
        "BYO_CLIENT",
        "BYO_SOCKET",
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "SSH_TTY",
    ] {
        command.env_remove(name);
    }
    command
        .env("BYO_CONFIG", config)
        .env("BYO_SESSION", "1")
        .env("XDG_CURRENT_DESKTOP", "BYO")
        .current_dir(byo_kit::folders::home())
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    // SAFETY: Between `fork` and `exec`, this only makes a system call. The connection ends some time, and all that belongs to it
    // with it, but the session goes on.
    unsafe {
        command.pre_exec(|| match libc::setsid() {
            -1 => Err(io::Error::last_os_error()),
            _ => Ok(()),
        })
    };
    command.spawn()
}

fn write(path: &Path, text: &str) -> io::Result<()> {
    std::fs::write(path, text)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
}

/// What a desktop here runs: the same as in `byo-session`, or that of the sources if this was only built
fn base(programs: &Path) -> Option<PathBuf> {
    let own = std::env::var_os("BYO_CONFIG").map(PathBuf::from);
    let installed = programs
        .parent()
        .map(|p| p.join("share/byo-os/system.toml"));
    let built = programs
        .ancestors()
        .map(|p| p.join("system/orchestrator/config/system.toml"));
    let mut all = own
        .into_iter()
        .chain(["/etc/byo-os/system.toml".into()])
        .chain(installed)
        .chain(built);
    all.find(|p| p.is_file())
}

/// The same daemons, with us instead of the compositor, and once more for whoever is connected
fn adapt(base: &str, programs: &Path, own: &Path) -> Result<String, String> {
    let mut config = base.parse::<Table>().map_err(|e| e.to_string())?;
    let processes = config.get_mut("process").and_then(Value::as_array_mut);
    let processes = processes.ok_or("it has no programs")?;
    let mut has_compositor = false;
    processes.retain_mut(|process| {
        let Some(process) = process.as_table_mut() else {
            return false;
        };
        let command = process.get("command").and_then(Value::as_str);
        let command = command.unwrap_or_default().to_owned();
        let (name, new) = program(&command, programs);
        match name {
            // Only the desktop is what other devices know as this computer.
            "byo-remote-host" | "byo-remote-shell" | "byo-devices" => return false,
            // There can be another one to try something out.
            "byo-compositor" if has_compositor => return false,
            "byo-compositor" => {
                has_compositor = true;
                // Whoever is connected may have one of their own, so this is only in front of them.
                let args = vec![Value::from("--compositor")];
                process.insert("args".into(), Value::Array(args));
                process.insert("command".into(), Value::String(quoted(own)));
                process.insert("essential".into(), Value::Boolean(true));
                return true;
            }
            _ => {}
        }
        if let Some(new) = new {
            process.insert("command".into(), Value::String(new));
        }
        true
    });
    if !has_compositor {
        return Err("it has no compositor".into());
    }
    let list = |all: &[&str]| Value::Array(all.iter().map(|v| Value::from(*v)).collect());
    let mut process = Table::new();
    process.insert("name".into(), Value::from(NAME));
    process.insert("command".into(), Value::String(quoted(own)));
    process.insert("args".into(), list(&["--session"]));
    process.insert("profile".into(), list(&["screens", "input"]));
    // Someone who is connected can end it.
    process.insert("rules".into(), list(&["allow end *"]));
    processes.push(Value::Table(process));
    toml::to_string(&config).map_err(|e| e.to_string())
}

/// The name of the program that a command runs, and a better command. What is built already doesn't need `cargo run`, which
/// wouldn't pass on arguments like that either.
fn program<'a>(command: &'a str, programs: &Path) -> (&'a str, Option<String>) {
    let mut words = command.split_whitespace();
    let first = words.next().unwrap_or_default();
    if (first, words.next(), words.next()) == ("cargo", Some("run"), Some("-p"))
        && let Some(package) = words.next()
    {
        // Some packages have several.
        let name = match (words.next(), words.next()) {
            (Some("--bin"), Some(name)) => name,
            _ => package,
        };
        let built = programs.join(name);
        let new = match built.is_file() {
            true => quoted(&built),
            false => format!("cargo run -p {package} --bin {name} --"),
        };
        return (name, Some(new));
    }
    (first.rsplit('/').next().unwrap_or(first), None)
}

/// As the orchestrator reads commands
fn quoted(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adapted(base: &str) -> Vec<Table> {
        let text = adapt(base, Path::new("/nowhere"), Path::new("/bin/it's")).unwrap();
        let config: Table = text.parse().unwrap();
        let all = config["process"].as_array().unwrap().iter();
        all.map(|p| p.as_table().unwrap().clone()).collect()
    }

    fn find<'a>(all: &'a [Table], name: &str) -> &'a Table {
        let mut all = all.iter();
        all.find(|p| p["name"].as_str() == Some(name)).unwrap()
    }

    #[test]
    fn the_same_without_a_window() {
        for base in [
            include_str!("../../../system/boot/system.toml"),
            include_str!("../../../system/orchestrator/config/system.toml"),
        ] {
            let all = adapted(base);
            let compositor = find(&all, "compositor");
            assert_eq!(compositor["args"].as_array().unwrap().len(), 1);
            assert_eq!(compositor["args"][0].as_str(), Some("--compositor"));
            assert_eq!(compositor["command"].as_str(), Some("'/bin/it'\\''s'"));
            let own = find(&all, NAME);
            assert_eq!(own["command"].as_str(), Some("'/bin/it'\\''s'"));
            // The one that shares a desktop has nothing to do there.
            let ours = |p: &&Table| p["command"].as_str().unwrap().contains("remote-host");
            assert_eq!(all.iter().filter(ours).count(), 0);
            let windows = find(&all, "windows");
            assert!(windows["rules"].as_array().is_some(), "the rest stays");
        }
    }

    #[test]
    fn programs_by_their_names() {
        let nowhere = Path::new("/nowhere");
        assert_eq!(program("/usr/bin/byo-text -v", nowhere), ("byo-text", None));
        let built = program("cargo run -p byo-text", nowhere);
        let one = program("cargo run -p byo-remote --bin byo-remote-shell", nowhere);
        assert_eq!(one.0, "byo-remote-shell");
        assert_eq!(
            built,
            (
                "byo-text",
                Some("cargo run -p byo-text --bin byo-text --".into())
            )
        );
        assert!(adapt("process = []", nowhere, nowhere).is_err());
        assert!(adapt("a = ", nowhere, nowhere).is_err());
    }
}

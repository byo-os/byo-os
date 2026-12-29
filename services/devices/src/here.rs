//! Whether someone is really at this computer: their password, and whether a program was started here.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::net::From as Caller;

/// PAM waits a moment after a wrong password.
const PATIENCE: Duration = Duration::from_secs(30);

/// `byo-lock --check` gets the password on stdin and ends with 0 if it is right, and with 1 if it is wrong. Everything else means
/// that nobody can know.
pub fn check_password(program: &Path, password: &str) -> Result<bool, String> {
    let mut child = Command::new(program)
        .arg("--check")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("{} can't be started: {e}", program.display()))?;
    if let Some(mut stdin) = child.stdin.take() {
        // If it has ended already, its answer says why.
        let _ = stdin.write_all(password.as_bytes());
    }
    let since = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if since.elapsed() < PATIENCE => std::thread::sleep(Duration::from_millis(20)),
            result => {
                let _ = child.kill();
                let _ = child.wait();
                // This isn't the same as a computer without passwords.
                tracing::warn!("a password couldn't be checked: {result:?}");
                return Ok(false);
            }
        }
    };
    match status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err("passwords can't be checked on this computer".into()),
    }
}

/// logind knows for each program whether its session came over the network. What isn't in a session was started by something else,
/// such as a stream of ours, so it doesn't count.
#[cfg(target_os = "linux")]
pub fn is_here(from: Caller) -> bool {
    use zbus::Connection;
    use zbus::{OwnedObjectPath, OwnedVariant};

    const LOGIND: &str = "org.freedesktop.login1";
    const PATH: &str = "/org/freedesktop/login1";

    async fn is_remote(process: u32) -> zbus::Result<bool> {
        let connection = Connection::system().await?;
        let manager = Some("org.freedesktop.login1.Manager");
        let process = (process,);
        let answer =
            connection.call_method(Some(LOGIND), PATH, manager, "GetSessionByPID", &process);
        let session: OwnedObjectPath = answer.await?.body().deserialize()?;
        let properties = Some("org.freedesktop.DBus.Properties");
        let what = ("org.freedesktop.login1.Session", "Remote");
        let answer =
            connection.call_method(Some(LOGIND), session.as_str(), properties, "Get", &what);
        let value: OwnedVariant = answer.await?.body().deserialize()?;
        bool::try_from(value).map_err(zbus::Error::from)
    }

    let Some(process) = from.process.and_then(|p| u32::try_from(p).ok()) else {
        return false;
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    let asked = runtime.map(|r| {
        r.block_on(async { tokio::time::timeout(Duration::from_secs(5), is_remote(process)).await })
    });
    matches!(asked, Ok(Ok(Ok(false))))
}

/// macOS doesn't say it, but always has a screen for the question.
#[cfg(not(target_os = "linux"))]
pub fn is_here(_: Caller) -> bool {
    false
}

/// Whether this person can get the rights of an administrator, which others can only borrow from them
pub fn is_administrator() -> bool {
    if rustix::process::getuid().is_root() {
        return true;
    }
    let own: Vec<u32> = rustix::process::getgroups()
        .unwrap_or_default()
        .into_iter()
        .chain([rustix::process::getgid()])
        .map(rustix::process::Gid::as_raw)
        .collect();
    // The group `admin` of a Mac
    if cfg!(target_os = "macos") {
        return own.contains(&80);
    }
    let groups = std::fs::read_to_string("/etc/group").unwrap_or_default();
    administrators(&groups).any(|id| own.contains(&id))
}

/// The numbers of the groups that systems have for this
fn administrators(groups: &str) -> impl Iterator<Item = u32> {
    groups.lines().filter_map(|line| {
        let mut parts = line.split(':');
        let name = parts.next()?;
        let id = parts.nth(1)?.parse().ok()?;
        matches!(name, "wheel" | "sudo" | "admin").then_some(id)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_program_says_about_a_password() {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!("byo-devices-check-{}", std::process::id()));
        let script =
            "#!/bin/sh\nread -r word\n[ \"$word\" = none ] && exit 2\n[ \"$word\" = right ]\n";
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(check_password(&path, "right\n"), Ok(true));
        assert_eq!(check_password(&path, "wrong\n"), Ok(false));
        assert!(check_password(&path, "none\n").is_err());
        std::fs::remove_file(&path).unwrap();
        assert!(check_password(&path, "right\n").is_err());
    }

    #[test]
    fn groups_of_administrators() {
        let text = "root:x:0:\nsudo:x:27:ana\nusers:x:100:\nwheel:x\nwheel:x:998:";
        assert_eq!(administrators(text).collect::<Vec<_>>(), [27, 998]);
    }

    #[test]
    fn nobody_knows_a_program_without_a_number() {
        assert!(!is_here(Caller {
            user: 0,
            process: None
        }));
    }
}

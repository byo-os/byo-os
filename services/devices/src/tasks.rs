//! What someone who manages this computer can have it do, without seeing its screen. Each task is one program with fixed arguments, or none:
//! a command that they could choose would be able to change who may manage it, and to delete the log about that.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use byo_kit::{component, formats, programs};
use byo_kit::{tr, trn};

/// Where apps are from
const SOURCE: &str = "flathub";
const SHORT: Duration = Duration::from_secs(30);
/// Large updates over a slow connection
const LONG: Duration = Duration::from_secs(40 * 60);
/// How much of an answer is sent, in bytes. The end of it says the most.
const LONGEST: usize = 30 << 10;
/// What a program may say before that
const LARGEST: usize = 4 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Task {
    Status,
    Logs,
    Updates,
    /// An app, by its ID
    Install(String),
    Lock,
    Restart,
}

impl Task {
    pub fn parse(name: &str, app: &str) -> Option<Self> {
        Some(match name {
            "status" => Self::Status,
            "logs" => Self::Logs,
            "updates" => Self::Updates,
            "install" if is_app(app) => Self::Install(app.to_owned()),
            "lock" => Self::Lock,
            "restart" => Self::Restart,
            _ => return None,
        })
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Status => "status",
            Self::Logs => "logs",
            Self::Updates => "updates",
            Self::Install(_) => "install",
            Self::Lock => "lock",
            Self::Restart => "restart",
        }
    }

    pub fn app(&self) -> &str {
        match self {
            Self::Install(app) => app,
            _ => "",
        }
    }

    /// What people see here while it is done, if it takes long
    pub fn title(&self) -> Option<String> {
        match self {
            Self::Updates => Some(tr!("Installing updates").into()),
            Self::Install(app) => Some(tr!("Installing “{app}”", app)),
            _ => None,
        }
    }
}

/// Whether a script may do it without anyone who enters a passphrase, if someone has allowed that
pub fn is_for_scripts(name: &str) -> bool {
    matches!(name, "status" | "updates")
}

/// The ID of an app, such as `org.gnome.Maps`. It can't be an option of a program.
fn is_app(id: &str) -> bool {
    let is_part = |part: &str| {
        let is_fine = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-';
        !part.is_empty() && part.bytes().all(is_fine) && !part.starts_with('-')
    };
    id.len() <= 255 && id.split('.').count() >= 3 && id.split('.').all(is_part)
}

fn updater() -> Option<PathBuf> {
    component::program("pkcon").filter(|_| cfg!(target_os = "linux"))
}

fn installer() -> Option<PathBuf> {
    component::program("flatpak").filter(|_| cfg!(target_os = "linux"))
}

fn reader() -> Option<(PathBuf, &'static [&'static str])> {
    if cfg!(target_os = "macos") {
        return Some((
            "/usr/bin/log".into(),
            &["show", "--last", "10m", "--style", "compact"],
        ));
    }
    let program = component::program("journalctl")?;
    Some((program, &["--no-pager", "-n", "200", "-o", "short-iso"]))
}

/// The tasks that are possible on this computer
pub fn available() -> Vec<&'static str> {
    let all = [
        ("status", true),
        ("logs", reader().is_some()),
        ("updates", updater().is_some()),
        ("install", installer().is_some()),
        ("lock", true),
        ("restart", can_restart()),
    ];
    let there = all.into_iter().filter(|(_, is_there)| *is_there);
    there.map(|(name, _)| name).collect()
}

/// Do it, which can take long, and say what came of it. `lock` isn't one of those, as only the lock screen can do it.
pub fn run(task: &Task) -> Result<String, String> {
    match task {
        Task::Status => Ok(status()),
        Task::Logs => {
            let (program, args) = reader().ok_or(tr!("There is no log."))?;
            Ok(end_of(&say(&program, args, SHORT, &[])?))
        }
        Task::Updates => {
            let program = updater().ok_or(tr!("There is no program for updates."))?;
            // 5: there was nothing to do.
            let args = ["--noninteractive", "--plain", "update"];
            Ok(end_of(&say(&program, &args, LONG, &[5])?))
        }
        Task::Install(app) => {
            let program = installer().ok_or(tr!("There is no program for apps."))?;
            let args = [
                "install",
                "--user",
                "--noninteractive",
                "--assumeyes",
                SOURCE,
                app,
            ];
            Ok(end_of(&say(&program, &args, LONG, &[])?))
        }
        Task::Restart => restart().map(|()| String::new()),
        Task::Lock => Err(tr!("The screen can’t be locked.").into()),
    }
}

/// What a program says. `fine` are the codes other than 0 that aren't an error.
fn say(program: &Path, args: &[&str], patience: Duration, fine: &[i32]) -> Result<String, String> {
    let mut command = Command::new(program);
    command.args(args).env("LC_ALL", "C.UTF-8");
    let done = programs::run_up_to(&mut command, patience, LARGEST).map_err(|e| {
        tr!(
            "{program} doesn’t work: {error}",
            program = program.display(),
            error = e
        )
    })?;
    let is_fine = done.is_right() || done.code.is_some_and(|c| fine.contains(&c));
    match is_fine {
        true => Ok(done.text()),
        false => Err(end_of(&format!("{}\n{}", done.text(), done.errors))),
    }
}

/// Whole lines at the end of a text, without anything that a terminal would take for a command
fn end_of(text: &str) -> String {
    let clean: String = text
        .chars()
        .filter(|c| *c == '\n' || *c == '\t' || !c.is_control())
        .collect();
    let clean = clean.trim();
    if clean.len() <= LONGEST {
        return clean.to_owned();
    }
    let mut from = clean.len() - LONGEST;
    while !clean.is_char_boundary(from) {
        from += 1;
    }
    let rest = &clean[from..];
    let line = rest.find('\n').map_or(0, |at| at + 1);
    rest[line..].to_owned()
}

fn status() -> String {
    let mut lines = vec![
        crate::system::info().system,
        // Translators: How long a computer has been on, such as “On for 2 days and 3 hours”
        tr!(
            "On for {duration}",
            duration = how_long(crate::clock::since_start())
        ),
    ];
    let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from);
    if let Ok(disk) = rustix::fs::statvfs(&home) {
        let bytes = |blocks: u64| formats::bytes(blocks.saturating_mul(disk.f_frsize));
        lines.push(tr!(
            "{free} of {total} available",
            free = bytes(disk.f_bavail),
            total = bytes(disk.f_blocks)
        ));
    }
    lines.join("\n")
}

/// The two largest parts are enough.
fn how_long(time: Duration) -> String {
    let minutes = time.as_secs() / 60;
    let (days, hours) = (minutes / 1440, minutes / 60 % 24);
    let parts = [
        (days, trn!("{count} day", "{count} days", days)),
        (hours, trn!("{count} hour", "{count} hours", hours)),
        (
            minutes % 60,
            trn!("{count} minute", "{count} minutes", minutes % 60),
        ),
    ];
    let parts = parts.into_iter().skip_while(|(count, _)| *count == 0);
    let shown: Vec<String> = parts
        .take(2)
        .filter(|(count, _)| *count > 0)
        .map(|(_, text)| text)
        .collect();
    match shown.is_empty() {
        true => tr!("less than a minute").into(),
        false => formats::list(&shown),
    }
}

#[cfg(target_os = "linux")]
fn can_restart() -> bool {
    Path::new("/run/systemd/system").exists()
}

/// logind asks polkit whether this person may. Nobody is asked for a password.
#[cfg(target_os = "linux")]
fn restart() -> Result<(), String> {
    use zbus::Connection;

    let ask = async {
        let connection = Connection::system().await?;
        let manager = Some("org.freedesktop.login1.Manager");
        let is_interactive = (false,);
        connection
            .call_method(
                Some("org.freedesktop.login1"),
                "/org/freedesktop/login1",
                manager,
                "Reboot",
                &is_interactive,
            )
            .await
            .map(|_| ())
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let asked = runtime.block_on(async { tokio::time::timeout(SHORT, ask).await });
    match asked {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => Err(tr!("The system doesn’t allow it: {error}", error = e)),
        Err(_) => Err(tr!("The system doesn’t answer.").into()),
    }
}

/// Nothing on a Mac does this without `root` or a question on the screen.
#[cfg(not(target_os = "linux"))]
fn can_restart() -> bool {
    false
}

#[cfg(not(target_os = "linux"))]
fn restart() -> Result<(), String> {
    Err(tr!("This computer can’t be restarted from elsewhere.").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_known() {
        for name in ["status", "logs", "updates", "lock", "restart"] {
            assert_eq!(Task::parse(name, "").unwrap().name(), name);
        }
        let install = Task::parse("install", "org.gnome.Maps").unwrap();
        assert_eq!(
            (install.name(), install.app()),
            ("install", "org.gnome.Maps")
        );
        for app in [
            "",
            "maps",
            "a.b",
            "--user",
            "org.gnome.--from",
            "org..Maps",
            "org.x.a b",
            "org.x.a;b",
            "org/x.a.b",
        ] {
            assert_eq!(Task::parse("install", app), None, "{app}");
        }
        assert_eq!(Task::parse("install", &"a.".repeat(200)), None);
        for name in ["", "command", "setting", "Status"] {
            assert_eq!(Task::parse(name, ""), None, "{name}");
        }
        assert!(is_for_scripts("status") && !is_for_scripts("restart"));
    }

    #[test]
    fn the_end_says_the_most() {
        assert_eq!(end_of(" a\x1b[31m\r\nb\n"), "a[31m\nb");
        let long: String = (0..10_000).map(|n| format!("ä line {n}\n")).collect();
        let end = end_of(&long);
        assert!(end.len() <= LONGEST && end.starts_with("ä line"));
        assert!(end.ends_with("ä line 9999"));
    }

    #[test]
    fn how_long_it_is_on() {
        let shown = |seconds| how_long(Duration::from_secs(seconds));
        assert_eq!(shown(5), tr!("less than a minute"));
        assert_eq!(shown(60), "1 minute");
        assert_eq!(shown(3 * 86_400 + 2 * 3600 + 60), "3 days and 2 hours");
        assert_eq!(shown(86_400 + 60), "1 day");
    }

    #[test]
    fn programs_that_fail() {
        let shell = Path::new("/bin/sh");
        let run = |script: &str, fine: &[i32]| say(shell, &["-c", script], SHORT, fine);
        assert_eq!(run("echo hi", &[]), Ok("hi\n".into()));
        assert_eq!(run("echo no >&2; exit 5", &[]), Err("no".into()));
        assert_eq!(run("echo none; exit 5", &[5]), Ok("none\n".into()));
        assert!(status().lines().count() >= 2);
        assert!(available().contains(&"status"));
    }
}
